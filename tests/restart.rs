use std::{env, fs, io, path::PathBuf, process::Command};
use stratadb::{
    journal::Journal,
    wal::{encode, Record},
};

// A concurrent fork can keep a sibling test's file lock alive until exec.
// Exclude process creation while checking immediate reopen after a failed replay.
static PROCESS: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct TempLog(PathBuf);

impl TempLog {
    fn new(name: &str) -> Self {
        let dir = env::temp_dir().join(format!("strata-{}-{name}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir.join("events.wal"))
    }
}

impl Drop for TempLog {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
        let _ = fs::remove_dir(self.0.parent().unwrap());
    }
}

#[test]
fn resume_after_exit() {
    const PATH_VAR: &str = "STRATADB_TEST_CHILD_WAL";
    if let Some(path) = env::var_os(PATH_VAR) {
        let mut writer = Journal::open(path).unwrap();
        assert_eq!(writer.append(b"bid".to_vec(), None).unwrap(), 2);
        // Skip Rust destructors. Recovery must not rely on a graceful close.
        std::process::exit(42);
    }

    let log = TempLog::new("exit");
    let mut writer = Journal::create(&log.0).unwrap();
    writer.append(b"bid".to_vec(), Some(vec![99])).unwrap();
    assert!(matches!(Journal::open(&log.0), Err(e) if e.kind() == io::ErrorKind::WouldBlock));
    drop(writer);

    let _guard = PROCESS.lock().unwrap();
    let status = Command::new(env::current_exe().unwrap())
        .args(["--exact", "resume_after_exit"])
        .env(PATH_VAR, &log.0)
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(42));

    let mut writer = Journal::open(&log.0).unwrap();
    assert_eq!(writer.table().get_at(b"bid", 1), Ok(Some(&[99][..])));
    assert_eq!(writer.table().get_at(b"bid", 2), Ok(None));
    assert_eq!(writer.append(b"bid".to_vec(), Some(vec![])).unwrap(), 3);
    drop(writer);
    let reopened = Journal::open(&log.0).unwrap();
    assert_eq!(reopened.table().get_at(b"bid", 3), Ok(Some(&[][..])));
}

#[test]
fn damaged_logs_stay_byte_for_byte_intact() {
    let _guard = PROCESS.lock().unwrap();
    let log = TempLog::new("damage");
    let frame = |sequence| {
        encode(&Record {
            sequence,
            key: vec![1],
            value: Some(vec![2]),
        })
        .unwrap()
    };
    let first = frame(1);
    let second = frame(2);
    let reject = |tail: &[u8]| {
        let bytes = [first.as_slice(), tail].concat();
        fs::write(&log.0, &bytes).unwrap();
        assert_eq!(
            Journal::verify(&log.0).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        let error = Journal::open(&log.0).err().expect("accepted corrupt log");
        assert_eq!(
            error.kind(),
            io::ErrorKind::InvalidData,
            "tail length {}: {error}",
            tail.len()
        );
        assert_eq!(fs::read(&log.0).unwrap(), bytes);
    };
    for cut in 1..second.len() {
        reject(&second[..cut]);
    }
    reject(&frame(1));
    reject(&frame(3));
    let mut corrupt = second;
    *corrupt.last_mut().unwrap() ^= 1;
    reject(&corrupt);
    fs::write(&log.0, &first).unwrap();
    assert_eq!(Journal::open(&log.0).unwrap().table().snapshot(), 1);
}
