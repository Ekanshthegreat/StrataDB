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
