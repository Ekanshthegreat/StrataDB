use super::{invalid, Run};
use std::{io, path::Path};

/// A complete base followed by contiguous delta files, oldest first.
/// Callers must supply files from the same history. Sequence numbers alone
/// cannot identify two different databases.
pub struct RunSet {
    runs: Vec<Run>,
    snapshot: u64,
}

impl RunSet {
    pub fn open(paths: impl IntoIterator<Item = impl AsRef<Path>>) -> io::Result<Self> {
        let mut runs = Vec::new();
        let mut snapshot = 0;
        for path in paths {
            if !runs.is_empty() && snapshot == 0 {
                return Err(invalid("empty base cannot precede a delta"));
            }
            let run = Run::open_after(path, snapshot)?;
            snapshot = run.snapshot();
            runs.push(run);
        }
        if runs.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "missing base run",
            ));
        }
        Ok(Self { runs, snapshot })
    }

    pub fn snapshot(&self) -> u64 {
        self.snapshot
    }

    pub fn get_at(&mut self, key: &[u8], at: u64) -> io::Result<Option<Vec<u8>>> {
        self.runs.last().unwrap().validate_snapshot(at)?;
        for run in self.runs.iter_mut().rev() {
            if let Some(versions) = run.index.get(key) {
                // A visible tombstone is decisive. Only future versions permit fallback.
                if versions[0].sequence <= at {
                    return Run::read_visible(&mut run.reader, key, versions, at);
                }
            }
        }
        Ok(None)
    }
}

// One cursor per file. The heap orders equal keys by file number, so the
// version lists for each key arrive in increasing sequence order.
fn merge<'a>(
    indexes: impl Iterator<Item = &'a std::collections::BTreeMap<Vec<u8>, Vec<super::Location>>>,
    start: &[u8],
) -> impl Iterator<Item = (&'a [u8], usize, &'a [super::Location])> {
    use std::cmp::Reverse;
    use std::collections::BinaryHeap;
    use std::ops::Bound::{Included, Unbounded};
    let mut cursors: Vec<_> = indexes
        .map(|index| index.range::<[u8], _>((Included(start), Unbounded)))
        .collect();
    let mut heap = BinaryHeap::new();
    for (i, cursor) in cursors.iter().enumerate() {
        if let Some((key, _)) = cursor.clone().next() {
            heap.push(Reverse((key, i)));
        }
    }
    std::iter::from_fn(move || {
        let Reverse((key, i)) = heap.pop()?;
        let (_, versions) = cursors[i].next().unwrap();
        if let Some((next, _)) = cursors[i].clone().next() {
            heap.push(Reverse((next, i)));
        }
        Some((key.as_slice(), i, versions.as_slice()))
    })
}

impl RunSet {
    /// Scan [start, end) with at most one value read per distinct key.
    pub fn scan_at<'a>(
        &'a mut self,
        start: &[u8],
        end: &[u8],
        at: u64,
    ) -> io::Result<impl Iterator<Item = io::Result<(&'a [u8], Vec<u8>)>> + 'a> {
        self.runs.last().unwrap().validate_snapshot(at)?;
        if start > end {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "reversed range",
            ));
        }
        let end = end.to_vec();
        self.scan_from(start, at, move |key| key < end.as_slice())
    }

    /// Merge a byte prefix across files without constructing a sentinel key.
    /// An empty prefix includes every visible key.
    pub fn scan_prefix_at<'a>(
        &'a mut self,
        prefix: &[u8],
        at: u64,
    ) -> io::Result<impl Iterator<Item = io::Result<(&'a [u8], Vec<u8>)>> + 'a> {
        self.runs.last().unwrap().validate_snapshot(at)?;
        let bound = prefix.to_vec();
        self.scan_from(prefix, at, move |key| key.starts_with(&bound))
    }

    fn scan_from<'a>(
        &'a mut self,
        start: &[u8],
        at: u64,
        in_range: impl Fn(&[u8]) -> bool + 'a,
    ) -> io::Result<impl Iterator<Item = io::Result<(&'a [u8], Vec<u8>)>> + 'a> {
        let (indexes, mut readers): (Vec<_>, Vec<_>) = self
            .runs
            .iter_mut()
            .map(|r| (&r.index, &mut r.reader))
            .unzip();
        let mut rows = merge(indexes.into_iter(), start).peekable();
        let mut failed = false;
        Ok(std::iter::from_fn(move || {
            while !failed {
                let (key, i, versions) = rows.next()?;
                if !in_range(key) {
                    failed = true;
                    return None;
                }
                let mut selected = (i, versions);
                while rows.peek().is_some_and(|row| row.0 == key) {
                    let (_, j, later) = rows.next().unwrap();
                    if later[0].sequence <= at {
                        selected = (j, later);
                    }
                }
                match Run::read_visible(readers[selected.0], key, selected.1, at) {
                    Ok(Some(value)) => return Some(Ok((key, value))),
                    Ok(None) => continue,
                    Err(err) => {
                        failed = true;
                        return Some(Err(err));
                    }
                }
            }
            None
        }))
    }
}

#[cfg(unix)]
impl RunSet {
    /// Install a full current.run. Keep every historical version and tombstone.
    /// Input descriptors remain valid. The caller owns retirement of old files.
    pub fn compact(&mut self, directory: impl AsRef<Path>) -> io::Result<()> {
        use std::io::{BufWriter, Seek, SeekFrom, Write};
        Run::install(directory.as_ref(), |file| {
            let mut out = BufWriter::new(file);
            out.write_all(super::MAGIC)?;
            out.write_all(&self.snapshot.to_le_bytes())?;
            let (indexes, mut readers): (Vec<_>, Vec<_>) = self
                .runs
                .iter_mut()
                .map(|run| (&run.index, &mut run.reader))
                .unzip();
            for (key, i, versions) in merge(indexes.into_iter(), b"") {
                let reader = &mut readers[i];
                reader.seek(SeekFrom::Start(versions[0].offset))?;
                for location in versions {
                    let record = super::read_record(reader)?;
                    if record.key != key || record.sequence != location.sequence {
                        return Err(invalid("run changed during compaction"));
                    }
                    let frame = crate::wal::encode(&record)
                        .map_err(|_| invalid("invalid record during compaction"))?;
                    out.write_all(&frame)?;
                }
            }
            out.flush()?;
            out.get_ref().sync_all()
        })
    }
}
