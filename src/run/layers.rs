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
