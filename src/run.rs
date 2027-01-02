//! Immutable sorted runs. The header counts versions, including tombstones.
//! Frames reuse the WAL codec but are ordered by key, then sequence.
//! Opening verifies every frame and indexes offsets. Values stay on disk.
use crate::{wal, MemTable};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write},
    path::Path,
};

mod layers;
pub use layers::RunSet;

const DELTA: &[u8; 4] = b"STD1";
const MAGIC: &[u8; 4] = b"STR1";

struct Location {
    sequence: u64,
    offset: u64,
}

pub struct Run {
    reader: BufReader<File>,
    index: BTreeMap<Vec<u8>, Vec<Location>>,
    snapshot: u64,
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn read_record(reader: &mut impl Read) -> io::Result<wal::Record> {
    let mut header = [0; wal::HEADER];
    reader.read_exact(&mut header)?;
    let size = wal::frame_len(&header).map_err(|_| invalid("bad run header"))?;
    let mut frame = vec![0; size];
    frame[..wal::HEADER].copy_from_slice(&header);
    reader.read_exact(&mut frame[wal::HEADER..])?;
    match wal::decode(&frame) {
        Ok(wal::Decoded::Complete { record, .. }) => Ok(record),
        _ => Err(invalid("bad run record")),
    }
}

impl Run {
    /// Write a complete history to a fresh path. On error discard this file.
    /// Publishing the run and retiring the WAL are separate operations.
    pub fn write(path: impl AsRef<Path>, table: &MemTable) -> io::Result<()> {
        Self::write_file(File::create_new(path)?, table)
    }

    /// Replace current.run in an existing, single-writer directory on Unix.
    /// A reader that already opened the previous generation keeps its file.
    /// A directory sync error after rename means publication is uncertain.
    /// This standalone checkpoint never retires or truncates the journal.
    #[cfg(unix)]
    pub fn publish(directory: impl AsRef<Path>, table: &MemTable) -> io::Result<()> {
        Self::install(directory.as_ref(), |file| Self::write_file(file, table))
    }

    #[cfg(unix)]
    fn install(directory: &Path, write: impl FnOnce(File) -> io::Result<()>) -> io::Result<()> {
        use std::fs;
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);

        let parent = File::open(directory)?;
        let (path, file) = loop {
            let id = NEXT.fetch_add(1, Ordering::Relaxed);
            let path = directory.join(format!(".run-{}-{id}.tmp", std::process::id()));
            match File::create_new(&path) {
                Ok(file) => break (path, file),
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(err),
            }
        };
        let publish = write(file).and_then(|()| fs::rename(&path, directory.join("current.run")));
        if let Err(err) = publish {
            let _ = fs::remove_file(path);
            return Err(err);
        }
        parent.sync_all()
    }

    fn write_file(file: File, table: &MemTable) -> io::Result<()> {
        Self::write_versions(file, table, 0)
    }

    /// Flush only (base, snapshot] from the same cumulative history.
    /// A delta is readable only with its predecessors through RunSet.
    pub fn write_delta(path: impl AsRef<Path>, table: &MemTable, base: u64) -> io::Result<()> {
        if base == 0 || base >= table.snapshot() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected a nonempty delta after a base run",
            ));
        }
        Self::write_versions(File::create_new(path)?, table, base)
    }

    fn write_versions(file: File, table: &MemTable, base: u64) -> io::Result<()> {
        let mut out = BufWriter::new(file);
        out.write_all(if base == 0 { MAGIC } else { DELTA })?;
        out.write_all(&table.snapshot().to_le_bytes())?;
        if base != 0 {
            out.write_all(&base.to_le_bytes())?;
        }
        for (key, versions) in &table.entries {
            let start = versions.partition_point(|v| v.sequence <= base);
            for version in &versions[start..] {
                let record = wal::Record {
                    key: key.clone(),
                    value: version.value.clone(),
                    sequence: version.sequence,
                };
                let bytes = wal::encode(&record).map_err(|_| {
                    io::Error::new(io::ErrorKind::InvalidInput, "record exceeds run limits")
                })?;
                out.write_all(&bytes)?;
            }
        }
        out.flush()?;
        out.get_ref().sync_all()
    }

    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        Self::open_after(path, 0)
    }

    fn open_after(path: impl AsRef<Path>, base: u64) -> io::Result<Self> {
        let mut reader = BufReader::new(File::open(path)?);
        let mut header = [0; 12];
        reader.read_exact(&mut header)?;
        if &header[..4] != if base == 0 { MAGIC } else { DELTA } {
            return Err(invalid("unknown run format"));
        }
        let snapshot = u64::from_le_bytes(header[4..].try_into().unwrap());
        if base != 0 {
            let mut previous = [0; 8];
            reader.read_exact(&mut previous)?;
            if u64::from_le_bytes(previous) != base || snapshot <= base {
                return Err(invalid("gap or overlap between runs"));
            }
        }
        let count = snapshot - base;
        let payload = reader
            .get_ref()
            .metadata()?
            .len()
            .saturating_sub(reader.stream_position()?);
        if count > payload / (wal::HEADER as u64 + 4) {
            return Err(invalid("record count exceeds run size"));
        }
        let mut seen = vec![false; usize::try_from(count).map_err(|_| invalid("run too large"))?];
        let mut index: BTreeMap<Vec<u8>, Vec<Location>> = BTreeMap::new();
        for _ in 0..count {
            let offset = reader.stream_position()?;
            let record = read_record(&mut reader)?;
            if record.sequence <= base
                || record.sequence > snapshot
                || index.last_key_value().is_some_and(|(k, _)| k > &record.key)
            {
                return Err(invalid("invalid run order or sequence"));
            }
            // The codec rejects zero. Each run contains each revision once,
            // even when neighboring frames belong to different keys.
            let present = &mut seen[(record.sequence - base - 1) as usize];
            if *present {
                return Err(invalid("duplicate sequence"));
            }
            *present = true;
            let versions = index.entry(record.key).or_default();
            if versions
                .last()
                .is_some_and(|v| v.sequence >= record.sequence)
            {
                return Err(invalid("versions out of order"));
            }
            versions.push(Location {
                sequence: record.sequence,
                offset,
            });
        }
        if reader.read(&mut [0])? != 0 {
            return Err(invalid("trailing run data"));
        }
        Ok(Self {
            reader,
            index,
            snapshot,
        })
    }

    /// Stream visible rows in byte order over [start, end). Only the current
    /// value is materialized. Stop at the first unreadable frame.
    pub fn scan_at<'a>(
        &'a mut self,
        start: &[u8],
        end: &[u8],
        at: u64,
    ) -> io::Result<impl Iterator<Item = io::Result<(&'a [u8], Vec<u8>)>> + 'a> {
        use std::ops::Bound::Excluded;
        self.validate_snapshot(at)?;
        if start > end {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "reversed range",
            ));
        }
        Ok(self.visible_range(start, Excluded(end), at))
    }

    /// Scan [start, end) from the greatest key down. Taking the first N rows
    /// reads only the suffix needed, even when the range spans the whole run.
    pub fn scan_rev_at<'a>(
        &'a mut self,
        start: &[u8],
        end: &[u8],
        at: u64,
    ) -> io::Result<impl Iterator<Item = io::Result<(&'a [u8], Vec<u8>)>> + 'a> {
        use std::ops::Bound::{Excluded, Included};
        self.validate_snapshot(at)?;
        if start > end {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "reversed range",
            ));
        }
        let keys = self
            .index
            .range::<[u8], _>((Included(start), Excluded(end)));
        Ok(Self::visible_rows(&mut self.reader, keys.rev(), at))
    }

    /// Stream a byte prefix at a historical snapshot. An empty prefix scans all keys.
    pub fn scan_prefix_at<'a>(
        &'a mut self,
        prefix: &[u8],
        at: u64,
    ) -> io::Result<impl Iterator<Item = io::Result<(&'a [u8], Vec<u8>)>> + 'a> {
        self.validate_snapshot(at)?;
        let keys = Self::prefix_keys(&self.index, prefix);
        Ok(Self::visible_rows(&mut self.reader, keys, at))
    }

    /// Read the largest visible keys for a prefix first, without buffering values.
    pub fn scan_prefix_rev_at<'a>(
        &'a mut self,
        prefix: &[u8],
        at: u64,
    ) -> io::Result<impl Iterator<Item = io::Result<(&'a [u8], Vec<u8>)>> + 'a> {
        self.validate_snapshot(at)?;
        let keys = Self::prefix_keys(&self.index, prefix);
        Ok(Self::visible_rows(&mut self.reader, keys.rev(), at))
    }

    fn prefix_keys<'a>(
        index: &'a BTreeMap<Vec<u8>, Vec<Location>>,
        prefix: &[u8],
    ) -> std::collections::btree_map::Range<'a, Vec<u8>, Vec<Location>> {
        use std::ops::Bound::{Excluded, Included, Unbounded};
        // Carry past trailing 0xff bytes. All-0xff prefixes have no upper bound.
        let mut end = prefix.to_vec();
        while end.last() == Some(&u8::MAX) {
            end.pop();
        }
        let upper = match end.last_mut() {
            Some(byte) => {
                *byte += 1;
                Excluded(end.as_slice())
            }
            None => Unbounded,
        };
        index.range::<[u8], _>((Included(prefix), upper))
    }

    fn visible_range<'a>(
        &'a mut self,
        start: &[u8],
        end: std::ops::Bound<&[u8]>,
        at: u64,
    ) -> impl Iterator<Item = io::Result<(&'a [u8], Vec<u8>)>> + 'a {
        use std::ops::Bound::Included;
        let keys = self.index.range::<[u8], _>((Included(start), end));
        Self::visible_rows(&mut self.reader, keys, at)
    }

    fn visible_rows<'a>(
        reader: &'a mut BufReader<File>,
        mut keys: impl Iterator<Item = (&'a Vec<u8>, &'a Vec<Location>)> + 'a,
        at: u64,
    ) -> impl Iterator<Item = io::Result<(&'a [u8], Vec<u8>)>> + 'a {
        let mut failed = false;
        std::iter::from_fn(move || {
            if failed {
                return None;
            }
            for (key, versions) in keys.by_ref() {
                match Self::read_visible(reader, key, versions, at) {
                    Ok(Some(value)) => return Some(Ok((key.as_slice(), value))),
                    Ok(None) => continue,
                    Err(err) => {
                        failed = true;
                        return Some(Err(err));
                    }
                }
            }
            None
        })
    }

    /// Last visible key in [start, through] at the requested snapshot.
    /// Seek from the upper bound so an as-of lookup skips older values.
    pub fn last_at(
        &mut self,
        start: &[u8],
        through: &[u8],
        at: u64,
    ) -> io::Result<Option<(&[u8], Vec<u8>)>> {
        use std::ops::Bound::Included;
        self.validate_snapshot(at)?;
        if start > through {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "reversed range",
            ));
        }
        let keys = self
            .index
            .range::<[u8], _>((Included(start), Included(through)));
        Self::visible_rows(&mut self.reader, keys.rev(), at)
            .next()
            .transpose()
    }

    /// Highest sequence stored in this run, or zero for an empty run.
    pub fn snapshot(&self) -> u64 {
        self.snapshot
    }

    /// Read the latest version without requiring the original WAL.
    pub fn get(&mut self, key: &[u8]) -> io::Result<Option<Vec<u8>>> {
        self.get_at(key, self.snapshot())
    }

    /// Binary search the version index and read at most one value frame.
    pub fn get_at(&mut self, key: &[u8], at: u64) -> io::Result<Option<Vec<u8>>> {
        self.validate_snapshot(at)?;
        let Some(versions) = self.index.get(key) else {
            return Ok(None);
        };
        Self::read_visible(&mut self.reader, key, versions, at)
    }

    fn validate_snapshot(&self, at: u64) -> io::Result<()> {
        if at > self.snapshot {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "future snapshot",
            ));
        }
        Ok(())
    }

    fn read_visible(
        reader: &mut BufReader<File>,
        key: &[u8],
        versions: &[Location],
        at: u64,
    ) -> io::Result<Option<Vec<u8>>> {
        let end = versions.partition_point(|v| v.sequence <= at);
        let Some(location) = versions[..end].last() else {
            return Ok(None);
        };
        reader.seek(SeekFrom::Start(location.offset))?;
        let record = read_record(reader)?;
        if record.key != key || record.sequence != location.sequence {
            return Err(invalid("run changed after open"));
        }
        Ok(record.value)
    }
}
