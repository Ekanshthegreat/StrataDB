use std::{fs, path::PathBuf, process::Command};
use stratadb::journal::Journal;

// Avoid forking another test's child while this process owns a journal lock.
static PROCESS: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct Log(PathBuf);

impl Log {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("strata-cli-{}-{name}", std::process::id()));
        let log = Self(path);
        log.check(&["init"], "sequence 0");
        log
    }

    fn check(&self, args: &[&str], expected: &str) {
        let result = Command::new(env!("CARGO_BIN_EXE_strata"))
            .arg(&self.0)
            .args(args)
            .output()
            .unwrap();
        let error = String::from_utf8(result.stderr).unwrap();
        if expected == "error" {
            assert!(!result.status.success() && !error.is_empty(), "{args:?}");
            assert!(result.stdout.is_empty());
        } else {
            assert!(result.status.success(), "{args:?}: {error}");
            assert_eq!(
                String::from_utf8(result.stdout).unwrap().trim_end(),
                expected
            );
        }
    }
}

impl Drop for Log {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

#[test]
fn each_command_reopens_the_same_history() {
    let _guard = PROCESS.lock().unwrap();
    let log = Log::new("quotes");
    log.check(&["put", "B", "42"], "sequence 1");
    log.check(&["put", "A", ""], "sequence 2");
    log.check(&["delete", "B"], "sequence 3");
    log.check(&["get", "B"], "absent");
    log.check(&["get", "B", "--at", "1"], r#""42""#);
    log.check(&["scan", "A", "C", "--at", "2"], "\"A\" \"\"\n\"B\" \"42\"");
    log.check(&["scan", "A", "B"], r#""A" """#);
    log.check(&["get", "A", "--at", "4"], "error");
    log.check(&["init"], "error");
    log.check(&["inspect"], "verified 3 records");
}

#[test]
fn lock_and_checksum_errors_do_not_change_the_log() {
    let _guard = PROCESS.lock().unwrap();
    let log = Log::new("guard");
    let mut writer = Journal::open(&log.0).unwrap();
    writer.append(vec![1], Some(vec![255])).unwrap();
    log.check(&["inspect"], "error");
    log.check(&["delete", "A"], "error");
    drop(writer);
    log.check(&["get", "\x01"], r#""\xff""#);
    let mut bytes = fs::read(&log.0).unwrap();
    bytes.pop();
    fs::write(&log.0, &bytes).unwrap();
    log.check(&["inspect"], "error");
    log.check(&["get", "A", "--at", "0"], "error");
    log.check(&["put", "A", "100"], "error");
    assert_eq!(fs::read(&log.0).unwrap(), bytes);
}

#[test]
fn streaming_lookup_agrees_with_replay_at_every_revision() {
    let _guard = PROCESS.lock().unwrap();
    let log = Log::new("lookup");
    let mut writer = Journal::open(&log.0).unwrap();
    for (key, value) in [
        (1, Some(vec![5])),
        (2, Some(vec![6])),
        (1, None),
        (1, Some(vec![])),
    ] {
        writer.append(vec![key], value).unwrap();
    }
    drop(writer);
    let table = Journal::read(&log.0).unwrap();
    for at in 0..=table.snapshot() {
        for key in [1, 2, 3] {
            let actual = Journal::lookup(&log.0, &[key], Some(at)).unwrap();
            assert_eq!(actual.as_deref(), table.get_at(&[key], at).unwrap());
        }
    }
}
