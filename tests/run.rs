use std::{fs, io::ErrorKind};
use stratadb::{run::Run, MemTable};

#[test]
fn reordered_history_matches_every_memtable_snapshot() {
    let path = std::env::temp_dir().join(format!("strata-history-{}", std::process::id()));
    let mut table = MemTable::default();
    for i in 0..64_u8 {
        let key = vec![(i * 3) % 7];
        match i % 5 {
            0 => table.delete(key),
            1 => table.put(key, vec![]),
            _ => table.put(key, vec![i]),
        }
        .unwrap();
    }
    Run::write(&path, &table).unwrap();
    assert_eq!(
        Run::write(&path, &table).unwrap_err().kind(),
        ErrorKind::AlreadyExists
    );
    let mut run = Run::open(&path).unwrap();
    for at in 0..=table.snapshot() {
        for key in 0..8 {
            let result = run.get_at(&[key], at).unwrap();
            assert_eq!(result.as_deref(), table.get_at(&[key], at).unwrap());
        }
    }
    assert!(run.get_at(&[1], 65).is_err());
    drop(run);
    fs::remove_file(path).unwrap();
}

#[test]
fn damaged_frames_and_missing_whole_records_fail_open() {
    let path = std::env::temp_dir().join(format!("strata-damage-{}", std::process::id()));
    let mut table = MemTable::default();
    table.put(vec![1], vec![2]).unwrap();
    Run::write(&path, &table).unwrap();
    let mut bytes = fs::read(&path).unwrap();
    for cut in 0..bytes.len() {
        fs::write(&path, &bytes[..cut]).unwrap();
        assert!(Run::open(&path).is_err());
    }
    bytes.push(0);
    fs::write(&path, &bytes).unwrap();
    assert!(Run::open(&path).is_err());
    bytes.pop();
    *bytes.last_mut().unwrap() ^= 1;
    fs::write(&path, &bytes).unwrap();
    assert!(Run::open(&path).is_err());
    fs::remove_file(path).unwrap();
}

#[test]
fn different_keys_cannot_claim_the_same_revision() {
    use stratadb::wal::{encode, Record};
    let path = std::env::temp_dir().join(format!("strata-duplicate-{}", std::process::id()));
    let mut bytes = b"STR1".to_vec();
    bytes.extend_from_slice(&2_u64.to_le_bytes());
    for key in [1, 2] {
        bytes.extend(
            encode(&Record {
                sequence: 1,
                key: vec![key],
                value: None,
            })
            .unwrap(),
        );
    }
    fs::File::create_new(&path).unwrap();
    fs::write(&path, bytes).unwrap();
    assert!(matches!(Run::open(&path), Err(e) if e.kind() == ErrorKind::InvalidData));
    fs::remove_file(path).unwrap();
}
