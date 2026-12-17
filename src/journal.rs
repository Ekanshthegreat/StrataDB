//! New logs only. The caller owns directory durability and restart policy.
use crate::wal::{self, Record};
use std::{
    fs::File,
    io::{self, Write},
    path::Path,
};

pub struct Journal {
    file: File,
    sequence: u64,
    failed: bool,
}

impl Journal {
    pub fn create(path: impl AsRef<Path>) -> io::Result<Self> {
        Ok(Self {
            file: File::create_new(path)?,
            sequence: 0,
            failed: false,
        })
    }

    /// None deletes a key. An empty value is a put.
    /// After an I/O error the last record may be partial or already durable.
    pub fn append(&mut self, key: Vec<u8>, value: Option<Vec<u8>>) -> io::Result<u64> {
        if self.failed {
            return Err(io::Error::other("recovery required after failed WAL write"));
        }
        let sequence = self
            .sequence
            .checked_add(1)
            .ok_or_else(|| io::Error::other("sequence exhausted"))?;
        let bytes = wal::encode(&Record {
            sequence,
            key,
            value,
        })
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid WAL record"))?;
        self.failed = true;
        self.file.write_all(&bytes)?;
        self.file.sync_data()?;
        self.sequence = sequence;
        self.failed = false;
        Ok(sequence)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::BufReader;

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
            sequence: 0,
            failed: false,
        };
        assert!(log.append(vec![1], None).is_err());
        assert_eq!(log.sequence, 0);
        assert!(log.failed);
        assert_eq!(
            log.append(vec![2], None).unwrap_err().to_string(),
            "recovery required after failed WAL write"
        );
    }
}
