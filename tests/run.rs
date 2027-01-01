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
        let rows = run
            .scan_at(&[1], &[6], at)
            .unwrap()
            .collect::<std::io::Result<Vec<_>>>()
            .unwrap();
        let expected = table.scan_at(&[1], &[6], at).unwrap();
        assert_eq!(
            rows.iter()
                .map(|(k, v)| (*k, v.as_slice()))
                .collect::<Vec<_>>(),
            expected
        );
        let tail = run
            .scan_rev_at(&[1], &[6], at)
            .unwrap()
            .take(3)
            .collect::<std::io::Result<Vec<_>>>()
            .unwrap();
        assert_eq!(
            tail.iter()
                .map(|(k, v)| (*k, v.as_slice()))
                .collect::<Vec<_>>(),
            expected.into_iter().rev().take(3).collect::<Vec<_>>()
        );
        for key in 0..8 {
            let result = run.get_at(&[key], at).unwrap();
            assert_eq!(result.as_deref(), table.get_at(&[key], at).unwrap());
        }
    }
    assert!(run.get_at(&[1], 65).is_err());
    assert!(run.scan_at(b"a", b"b", 65).is_err());
    assert!(run.scan_at(b"b", b"a", 0).is_err());
    assert_eq!(run.scan_at(b"a", b"a", 0).unwrap().count(), 0);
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

#[test]
fn scan_stops_after_a_read_error() {
    let path = std::env::temp_dir().join(format!("strata-short-scan-{}", std::process::id()));
    let mut table = MemTable::default();
    table.put(vec![1], vec![10]).unwrap();
    table.put(vec![2], vec![20]).unwrap();
    Run::write(&path, &table).unwrap();
    let mut run = Run::open(&path).unwrap();
    fs::write(&path, []).unwrap();
    let mut rows = run.scan_at(&[1], &[3], 2).unwrap();
    assert!(rows.next().unwrap().is_err());
    assert!(rows.next().is_none());
    drop(rows);
    drop(run);
    fs::remove_file(path).unwrap();
}

#[cfg(unix)]
#[test]
fn publishing_replaces_the_file_without_invalidating_open_readers() {
    let dir = std::env::temp_dir().join(format!("strata-publish-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let current = dir.join("current.run");
    let mut table = MemTable::default();
    table.put(b"bid".to_vec(), vec![42]).unwrap();
    Run::publish(&dir, &table).unwrap();
    let mut old = Run::open(&current).unwrap();

    // A leftover staging file is never a candidate for reads.
    fs::write(dir.join(".run-0-0.tmp"), [0]).unwrap();
    table.delete(b"bid".to_vec()).unwrap();
    Run::publish(&dir, &table).unwrap();
    let mut new = Run::open(&current).unwrap();
    assert_eq!(old.get_at(b"bid", 1).unwrap(), Some(vec![42]));
    assert!(old.get_at(b"bid", 2).is_err());
    assert_eq!(new.get_at(b"bid", 1).unwrap(), Some(vec![42]));
    assert_eq!(new.get_at(b"bid", 2).unwrap(), None);
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(unix)]
#[test]
fn failed_checkpoint_preserves_previous_generation_and_removes_staging_file() {
    let dir = std::env::temp_dir().join(format!("strata-failed-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let mut table = MemTable::default();
    table.put(vec![1], vec![42]).unwrap();
    Run::publish(&dir, &table).unwrap();
    table
        .put(vec![2], vec![0; stratadb::wal::MAX_VALUE_BYTES + 1])
        .unwrap();
    assert_eq!(
        Run::publish(&dir, &table).unwrap_err().kind(),
        ErrorKind::InvalidInput
    );
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    let mut run = Run::open(dir.join("current.run")).unwrap();
    assert_eq!(run.get_at(&[1], 1).unwrap(), Some(vec![42]));
    assert!(run.get_at(&[2], 2).is_err());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn reopened_run_uses_its_own_snapshot_for_latest_reads() {
    let path = std::env::temp_dir().join(format!("strata-latest-{}", std::process::id()));
    let mut table = MemTable::default();
    table.put(vec![1], vec![10]).unwrap();
    table.put(vec![2], vec![]).unwrap();
    table.delete(vec![1]).unwrap();
    Run::write(&path, &table).unwrap();
    table.put(vec![1], vec![20]).unwrap();

    let mut run = Run::open(&path).unwrap();
    assert_eq!(run.snapshot(), 3);
    assert_eq!(run.get(&[1]).unwrap(), None);
    assert_eq!(run.get(&[2]).unwrap(), Some(vec![]));
    assert_eq!(run.get_at(&[1], 1).unwrap(), Some(vec![10]));
    fs::remove_file(path).unwrap();
}

#[test]
fn prefix_scans_handle_carry_and_historical_deletes() {
    let path = std::env::temp_dir().join(format!("strata-prefix-{}", std::process::id()));
    let mut table = MemTable::default();
    let keys = [
        vec![1],
        vec![1, 255],
        vec![1, 255, 0],
        vec![2],
        vec![255, 255],
    ];
    for key in &keys {
        table.put(key.clone(), key.clone()).unwrap();
    }
    table.delete(vec![1, 255]).unwrap();
    Run::write(&path, &table).unwrap();
    let mut run = Run::open(&path).unwrap();
    for at in 0..=table.snapshot() {
        for prefix in [&[][..], &[1], &[1, 255], &[3], &[255], &[255, 255]] {
            let actual = run
                .scan_prefix_at(prefix, at)
                .unwrap()
                .map(|row| row.unwrap().1)
                .collect::<Vec<_>>();
            let expected = keys
                .iter()
                .filter(|key| key.starts_with(prefix))
                .filter_map(|key| table.get_at(key, at).unwrap().map(<[u8]>::to_vec))
                .collect::<Vec<_>>();
            let reverse = run
                .scan_prefix_rev_at(prefix, at)
                .unwrap()
                .map(|row| row.unwrap().1)
                .collect::<Vec<_>>();
            assert!(reverse.iter().eq(expected.iter().rev()));
            assert_eq!(actual, expected);
        }
    }
    assert!(run.scan_prefix_rev_at(&[], table.snapshot() + 1).is_err());
    assert!(run.scan_prefix_at(&[], table.snapshot() + 1).is_err());
    fs::remove_file(path).unwrap();
}

#[test]
fn last_visible_key_matches_memory_across_deletes_and_reinserts() {
    let path = std::env::temp_dir().join(format!("strata-last-{}", std::process::id()));
    let mut table = MemTable::default();
    table.put(vec![1], vec![10]).unwrap();
    table.put(vec![3], vec![30]).unwrap();
    table.delete(vec![3]).unwrap();
    table.put(vec![4], vec![40]).unwrap();
    table.put(vec![3], vec![]).unwrap();
    Run::write(&path, &table).unwrap();
    let mut run = Run::open(&path).unwrap();
    for at in 0..=table.snapshot() {
        for start in 0..=5 {
            for end in start..=5 {
                let result = run.last_at(&[start], &[end], at).unwrap();
                assert_eq!(
                    result.as_ref().map(|(k, v)| (*k, v.as_slice())),
                    table.last_at(&[start], &[end], at).unwrap()
                );
            }
        }
    }
    assert!(run.last_at(&[2], &[1], 0).is_err());
    assert!(run.last_at(&[], &[4], table.snapshot() + 1).is_err());
    fs::remove_file(path).unwrap();
}
