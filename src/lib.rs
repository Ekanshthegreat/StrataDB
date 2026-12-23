//! [StrataDB](https://ekanshthegreat.github.io/StrataDB/) · [Log format](https://github.com/Ekanshthegreat/StrataDB/blob/main/docs/WAL.md)
//!
//! Ordered versions and single-writer log recovery.
pub mod journal;
pub mod run;
pub mod wal;

use std::collections::BTreeMap;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    SequenceExhausted,
    FutureSnapshot,
    InvalidRange,
}

struct Version {
    sequence: u64,
    value: Option<Vec<u8>>,
}

/// A single-writer memtable. Snapshot numbers belong to this instance; history
/// is retained indefinitely until a later storage/compaction layer owns it.
#[derive(Default)]
pub struct MemTable {
    sequence: u64,
    entries: BTreeMap<Vec<u8>, Vec<Version>>,
}

pub type Entry<'a> = (&'a [u8], &'a [u8]);

impl MemTable {
    pub fn snapshot(&self) -> u64 {
        self.sequence
    }

    pub fn put(&mut self, key: Vec<u8>, value: Vec<u8>) -> Result<u64, Error> {
        self.append(key, Some(value))
    }

    pub fn delete(&mut self, key: Vec<u8>) -> Result<u64, Error> {
        self.append(key, None)
    }

    fn append(&mut self, key: Vec<u8>, value: Option<Vec<u8>>) -> Result<u64, Error> {
        let sequence = self
            .sequence
            .checked_add(1)
            .ok_or(Error::SequenceExhausted)?;
        self.entries
            .entry(key)
            .or_default()
            .push(Version { sequence, value });
        self.sequence = sequence;
        Ok(sequence)
    }

    fn validate_snapshot(&self, snapshot: u64) -> Result<(), Error> {
        if snapshot > self.sequence {
            Err(Error::FutureSnapshot)
        } else {
            Ok(())
        }
    }

    fn visible(versions: &[Version], snapshot: u64) -> Option<&[u8]> {
        // Versions are appended in sequence order. Include tombstones in the
        // search so deleted keys cannot fall back to an older value.
        let end = versions.partition_point(|v| v.sequence <= snapshot);
        versions[..end].last()?.value.as_deref()
    }

    pub fn get_at(&self, key: &[u8], snapshot: u64) -> Result<Option<&[u8]>, Error> {
        self.validate_snapshot(snapshot)?;
        Ok(self
            .entries
            .get(key)
            .and_then(|versions| Self::visible(versions, snapshot)))
    }

    /// Greatest visible key in the inclusive range [start, through].
    /// Seek from the upper bound without materializing earlier entries.
    pub fn last_at(
        &self,
        start: &[u8],
        through: &[u8],
        snapshot: u64,
    ) -> Result<Option<Entry<'_>>, Error> {
        self.validate_snapshot(snapshot)?;
        if start > through {
            return Err(Error::InvalidRange);
        }
        use std::ops::Bound::Included;
        Ok(self
            .entries
            .range::<[u8], _>((Included(start), Included(through)))
            .rev()
            .find_map(|(key, versions)| {
                Self::visible(versions, snapshot).map(|value| (key.as_slice(), value))
            }))
    }

    /// Bytewise key order, including start and excluding end. Sequence zero
    /// represents the empty table. This materializes references, not value copies.
    pub fn scan_at(
        &self,
        start: &[u8],
        end: &[u8],
        snapshot: u64,
    ) -> Result<Vec<Entry<'_>>, Error> {
        self.validate_snapshot(snapshot)?;
        if start > end {
            return Err(Error::InvalidRange);
        }
        use std::ops::Bound::{Excluded, Included};
        Ok(self
            .entries
            .range::<[u8], _>((Included(start), Excluded(end)))
            .filter_map(|(key, versions)| {
                Self::visible(versions, snapshot).map(|v| (key.as_slice(), v))
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overwrites_and_deletes_preserve_old_reads() {
        let mut table = MemTable::default();
        let first = table.put(b"a".to_vec(), b"one".to_vec()).unwrap();
        let second = table.put(b"a".to_vec(), b"two".to_vec()).unwrap();
        let deleted = table.delete(b"a".to_vec()).unwrap();
        assert_eq!(table.get_at(b"a", 0), Ok(None));
        assert_eq!(table.get_at(b"a", first), Ok(Some(&b"one"[..])));
        assert_eq!(table.get_at(b"a", second), Ok(Some(&b"two"[..])));
        assert_eq!(table.get_at(b"a", deleted), Ok(None));
        table.put(b"a".to_vec(), Vec::new()).unwrap();
        assert_eq!(table.get_at(b"a", table.snapshot()), Ok(Some(&b""[..])));
        assert_eq!(table.get_at(b"a", deleted), Ok(None));
    }

    #[test]
    fn scans_are_ordered_half_open_and_hide_tombstones() {
        let mut table = MemTable::default();
        for key in [b"c", b"a", b"b", b"d"] {
            table.put(key.to_vec(), key.to_vec()).unwrap();
        }
        let before = table.snapshot();
        table.delete(b"b".to_vec()).unwrap();
        assert_eq!(
            table.scan_at(b"a", b"d", before).unwrap(),
            vec![
                (&b"a"[..], &b"a"[..]),
                (&b"b"[..], &b"b"[..]),
                (&b"c"[..], &b"c"[..])
            ]
        );
        assert_eq!(
            table.scan_at(b"a", b"d", table.snapshot()).unwrap(),
            vec![(&b"a"[..], &b"a"[..]), (&b"c"[..], &b"c"[..])]
        );
        assert!(table.scan_at(b"b", b"b", before).unwrap().is_empty());
        assert!(matches!(
            table.scan_at(b"d", b"a", before),
            Err(Error::InvalidRange)
        ));
    }

    #[test]
    fn future_reads_and_sequence_exhaustion_are_explicit() {
        let mut table = MemTable::default();
        assert_eq!(table.get_at(b"missing", 1), Err(Error::FutureSnapshot));
        table.sequence = u64::MAX;
        assert_eq!(
            table.put(b"a".to_vec(), vec![1]),
            Err(Error::SequenceExhausted)
        );
        assert!(table.entries.is_empty());
        assert_eq!(table.snapshot(), u64::MAX);
    }

    #[test]
    fn seeded_history_matches_an_independent_command_log() {
        let mut table = MemTable::default();
        let mut history: Vec<(Vec<u8>, Option<Vec<u8>>)> = Vec::new();
        let mut seed = 42_u64;
        for step in 0..1000_u64 {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            let key = vec![(seed >> 32) as u8 % 16];
            let value = if seed % 5 == 0 {
                None
            } else {
                Some(step.to_le_bytes().to_vec())
            };
            match &value {
                Some(v) => {
                    table.put(key.clone(), v.clone()).unwrap();
                }
                None => {
                    table.delete(key.clone()).unwrap();
                }
            }
            history.push((key, value));
            let snapshot = seed % (table.snapshot() + 1);
            for key in 0..16 {
                let expected = history[..snapshot as usize]
                    .iter()
                    .rev()
                    .find(|(k, _)| k == &[key])
                    .and_then(|(_, v)| v.as_deref());
                assert_eq!(table.get_at(&[key], snapshot).unwrap(), expected);
            }
        }
    }
}

/// Rebuild a full log starting at sequence one. No partial table escapes on error.
pub fn replay(bytes: &[u8]) -> Result<MemTable, ReplayError> {
    replay_reader(bytes)
}

/// Accepts a buffered file or byte slice. Only complete record boundaries allow EOF.
pub fn replay_reader(reader: impl std::io::BufRead) -> Result<MemTable, ReplayError> {
    let mut table = MemTable::default();
    visit_records(reader, |record| {
        table
            .append(record.key, record.value)
            .map_err(|_| ReplayError::Sequence)?;
        Ok(())
    })?;
    Ok(table)
}

// Recovery retains versions. Inspection only needs the last verified sequence.
fn visit_records(
    mut reader: impl std::io::BufRead,
    mut visit: impl FnMut(wal::Record) -> Result<(), ReplayError>,
) -> Result<u64, ReplayError> {
    let mut sequence = 0_u64;
    let mut frame = Vec::new();
    loop {
        match reader.fill_buf() {
            Ok([]) => return Ok(sequence),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(ReplayError::Io(e.kind())),
            Ok(_) => {}
        }
        let mut header = [0; wal::HEADER];
        reader.read_exact(&mut header).map_err(read_error)?;
        let len = wal::frame_len(&header).map_err(ReplayError::Corrupt)?;
        frame.resize(len, 0);
        frame[..wal::HEADER].copy_from_slice(&header);
        reader
            .read_exact(&mut frame[wal::HEADER..])
            .map_err(read_error)?;
        let wal::Decoded::Complete { record, .. } =
            wal::decode(&frame).map_err(ReplayError::Corrupt)?
        else {
            return Err(ReplayError::Incomplete);
        };
        if sequence.checked_add(1) != Some(record.sequence) {
            return Err(ReplayError::Sequence);
        }
        sequence = record.sequence;
        visit(record)?;
    }
}

fn read_error(error: std::io::Error) -> ReplayError {
    match error.kind() {
        std::io::ErrorKind::UnexpectedEof => ReplayError::Incomplete,
        kind => ReplayError::Io(kind),
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum ReplayError {
    Io(std::io::ErrorKind),
    Corrupt(wal::Error),
    Incomplete,
    Sequence,
}
