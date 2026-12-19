//! Single-writer log with a read-only view of acknowledged versions.
use crate::wal::{self, Record};
use crate::{replay_reader, MemTable, ReplayError};
use fs2::FileExt;
use std::{
    fs::File,
    io::{self, BufReader, Write},
    path::Path,
};

pub struct Journal {
    file: File,
    table: MemTable,
    failed: bool,
}

fn recover(file: &File) -> io::Result<MemTable> {
    replay_reader(BufReader::new(file)).map_err(replay_error)
}

fn replay_error(error: ReplayError) -> io::Error {
    match error {
        ReplayError::Io(kind) => io::Error::from(kind),
        other => io::Error::new(
            io::ErrorKind::InvalidData,
            format!("WAL replay failed: {other:?}"),
        ),
    }
}

impl Journal {
    /// Verify every frame under a shared lock without building a memtable.
    pub fn verify(path: impl AsRef<Path>) -> io::Result<u64> {
        let file = File::open(path)?;
        FileExt::try_lock_shared(&file)?;
        crate::visit_records(BufReader::new(file), |_| Ok(())).map_err(replay_error)
    }

    /// Keep just the last matching value at or before the requested snapshot.
    /// A damaged suffix still invalidates the read, even for an older snapshot.
    pub fn lookup(
        path: impl AsRef<Path>,
        key: &[u8],
        at: Option<u64>,
    ) -> io::Result<Option<Vec<u8>>> {
        let file = File::open(path)?;
        FileExt::try_lock_shared(&file)?;
        let mut value = None;
        let limit = at.unwrap_or(u64::MAX);
        let latest = crate::visit_records(BufReader::new(file), |record| {
            if record.sequence <= limit && record.key == key {
                value = record.value;
            }
            Ok(())
        })
        .map_err(replay_error)?;
        if at.is_some_and(|requested| requested > latest) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("latest sequence is {latest}"),
            ));
        }
        Ok(value)
    }

    /// Read a consistent snapshot without requesting write access.
    /// Once replay finishes, the returned table no longer needs the file lock.
    pub fn read(path: impl AsRef<Path>) -> io::Result<MemTable> {
        let file = File::open(path)?;
        FileExt::try_lock_shared(&file)?;
        recover(&file)
    }

    pub fn create(path: impl AsRef<Path>) -> io::Result<Self> {
        let file = File::create_new(path)?;
        file.try_lock_exclusive()?;
        Ok(Self {
            file,
            table: MemTable::default(),
            failed: false,
        })
    }

    /// Lock before reading so the validated prefix cannot change under us.
    /// Any incomplete or invalid record leaves the original file untouched.
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        let file = File::options().read(true).append(true).open(path)?;
        file.try_lock_exclusive()?;
        let table = recover(&file)?;
        Ok(Self {
            file,
            table,
            failed: false,
        })
    }

    pub fn table(&self) -> &MemTable {
        &self.table
    }

    /// None deletes a key. An empty value is a put.
    /// After an I/O error the last record may be partial or already durable.
    pub fn append(&mut self, key: Vec<u8>, value: Option<Vec<u8>>) -> io::Result<u64> {
        if self.failed {
            return Err(io::Error::other("recovery required after failed WAL write"));
        }
        let sequence = self
            .table
            .snapshot()
            .checked_add(1)
            .ok_or_else(|| io::Error::other("sequence exhausted"))?;
        let record = Record {
            sequence,
            key,
            value,
        };
        let bytes = wal::encode(&record)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid WAL record"))?;
        self.failed = true;
        self.file.write_all(&bytes)?;
        self.file.sync_data()?;
        // Only publish after sync. The exclusive borrow keeps the checked
        // sequence unchanged until this append.
        self.table
            .append(record.key, record.value)
            .expect("sequence already checked");
        self.failed = false;
        Ok(sequence)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restart_preserves_history_and_rejected_inputs_leave_no_gap() {
        let path =
            std::env::temp_dir().join(format!("stratadb-{}-restart.wal", std::process::id()));
        let mut log = Journal::create(&path).unwrap();
        let key = b"k".to_vec();
        assert_eq!(log.append(key.clone(), Some(vec![])).unwrap(), 1);
        assert_eq!(
            log.append(vec![0; wal::MAX_KEY_BYTES + 1], None)
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
        assert_eq!(log.append(key.clone(), None).unwrap(), 2);
        drop(log);
        assert!(matches!(Journal::create(&path),Err(e) if e.kind()==io::ErrorKind::AlreadyExists));
        let table = crate::replay_reader(BufReader::new(File::open(&path).unwrap())).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(table.get_at(&key, 1).unwrap(), Some(&[][..]));
        assert_eq!(table.get_at(&key, 2).unwrap(), None);
    }

    #[test]
    fn failed_write_blocks_later_appends() {
        let mut log = Journal {
            file: File::open("Cargo.toml").unwrap(),
            table: MemTable::default(),
            failed: false,
        };
        assert!(log.append(vec![1], None).is_err());
        assert_eq!(log.table().snapshot(), 0);
        assert!(log.failed);
        assert_eq!(
            log.append(vec![2], None).unwrap_err().to_string(),
            "recovery required after failed WAL write"
        );
    }
}
