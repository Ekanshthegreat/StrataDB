use std::{fs, path::PathBuf};
use stratadb::{
    run::{Run, RunSet},
    MemTable,
};

struct Fixture(PathBuf);
impl Fixture {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("strata-layers-{}-{name}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn files(&self) -> [PathBuf; 3] {
        ["base", "second", "third"].map(|f| self.0.join(f))
    }
    fn build(&self) -> MemTable {
        let [a, b, c] = self.files();
        let mut t = MemTable::default();
        for i in 0..90u8 {
            let k = vec![i % 7];
            if i % 4 == 0 {
                t.delete(k).unwrap();
            } else {
                t.put(k, vec![i]).unwrap();
            }
            match i {
                29 => Run::write(&a, &t).unwrap(),
                59 => Run::write_delta(&b, &t, 30).unwrap(),
                89 => Run::write_delta(&c, &t, 60).unwrap(),
                _ => {}
            }
        }
        t
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn point_reads_match_history_across_flushes() {
    let f = Fixture::new("point");
    let table = f.build();
    let mut runs = RunSet::open(f.files()).unwrap();
    assert_eq!(runs.snapshot(), table.snapshot());
    for at in 0..=table.snapshot() {
        for k in 0..8 {
            assert_eq!(
                runs.get_at(&[k], at).unwrap().as_deref(),
                table.get_at(&[k], at).unwrap()
            );
        }
    }
    assert!(runs.get_at(&[0], 91).is_err());
}

#[test]
fn reject_gaps_duplicates_and_orphan_deltas() {
    let f = Fixture::new("gap");
    let t = f.build();
    let [a, b, c] = f.files();
    assert!(Run::open(&b).is_err());
    assert!(RunSet::open([&a, &c]).is_err());
    assert!(RunSet::open([&a, &b, &b]).is_err());
    assert!(RunSet::open([&b, &c]).is_err());
    let empty = f.0.join("empty");
    assert!(Run::write_delta(&empty, &t, 90).is_err());
    assert!(!empty.exists());
}

#[test]
fn range_merge_matches_all_snapshots_and_bounds() {
    let f = Fixture::new("scan");
    let table = f.build();
    let mut runs = RunSet::open(f.files()).unwrap();
    for at in 0..=table.snapshot() {
        for (lo, hi) in [(0, 7), (2, 5), (3, 3), (8, 9)] {
            let rows = runs
                .scan_at(&[lo], &[hi], at)
                .unwrap()
                .collect::<std::io::Result<Vec<_>>>()
                .unwrap();
            assert_eq!(
                rows.iter()
                    .map(|(k, v)| (*k, v.as_slice()))
                    .collect::<Vec<_>>(),
                table.scan_at(&[lo], &[hi], at).unwrap()
            );
        }
    }
    assert!(runs.scan_at(b"z", b"a", 1).is_err());
    assert!(runs.scan_at(b"a", b"z", 91).is_err());
}

#[cfg(unix)]
#[test]
fn compaction_preserves_history_and_does_not_replace_a_good_run_on_failure() {
    let f = Fixture::new("compact");
    let table = f.build();
    let mut runs = RunSet::open(f.files()).unwrap();
    let published = f.0.join("current.run");
    let reference = f.0.join("reference");
    Run::write(&reference, &table).unwrap();
    runs.compact(&f.0).unwrap();
    let bytes = fs::read(&reference).unwrap();
    assert_eq!(fs::read(&published).unwrap(), bytes);
    let mut reopened = Run::open(&published).unwrap();
    for at in 0..=90 {
        for k in 0..7 {
            assert_eq!(
                reopened.get_at(&[k], at).unwrap(),
                runs.get_at(&[k], at).unwrap()
            );
        }
    }
    fs::write(&f.files()[1], []).unwrap();
    assert!(runs.compact(&f.0).is_err());
    assert_eq!(fs::read(&published).unwrap(), bytes);
    assert_eq!(fs::read_dir(&f.0).unwrap().count(), 5);
}

#[cfg(unix)]
#[test]
fn compacted_base_accepts_new_deltas_while_old_readers_keep_their_view() {
    let f = Fixture::new("restart");
    let [base, delta, next] = f.files();
    let mut table = MemTable::default();
    table.put(b"a".to_vec(), vec![]).unwrap();
    table.put(b"z".to_vec(), vec![1]).unwrap();
    Run::write(&base, &table).unwrap();
    table.delete(b"z".to_vec()).unwrap();
    table.put(b"m".to_vec(), vec![2]).unwrap();
    Run::write_delta(&delta, &table, 2).unwrap();
    RunSet::open([base, delta]).unwrap().compact(&f.0).unwrap();

    let current = f.0.join("current.run");
    let mut old = Run::open(&current).unwrap();
    table.put(b"z".to_vec(), vec![3]).unwrap();
    table.delete(b"m".to_vec()).unwrap();
    Run::write_delta(&next, &table, old.snapshot()).unwrap();
    let mut new = RunSet::open([&current, &next]).unwrap();
    new.compact(&f.0).unwrap();
    let mut reopened = Run::open(&current).unwrap();
    assert_eq!(old.snapshot(), 4);
    assert_eq!(old.get(b"z").unwrap(), None);
    assert_eq!(reopened.get(b"z").unwrap(), Some(vec![3]));
    for at in 0..=6 {
        let expected = table.scan_at(b"", b"zz", at).unwrap();
        for rows in [
            new.scan_at(b"", b"zz", at)
                .unwrap()
                .collect::<std::io::Result<Vec<_>>>()
                .unwrap(),
            reopened
                .scan_at(b"", b"zz", at)
                .unwrap()
                .collect::<std::io::Result<Vec<_>>>()
                .unwrap(),
        ] {
            assert_eq!(
                rows.iter()
                    .map(|(k, v)| (*k, v.as_slice()))
                    .collect::<Vec<_>>(),
                expected
            );
        }
    }
}

#[test]
fn layered_prefix_scans_match_a_full_run_at_every_snapshot() {
    let f = Fixture::new("prefix");
    let [base, delta, full] = f.files();
    let mut t = MemTable::default();
    for key in [&b"a\xff"[..], b"a\xffx", b"b", b"\xff", b"\xff\xffx"] {
        t.put(key.to_vec(), vec![1]).unwrap();
    }
    Run::write(&base, &t).unwrap();
    let cut = t.snapshot();
    t.delete(b"a\xff".to_vec()).unwrap();
    t.put(b"\xff".to_vec(), vec![2]).unwrap();
    t.put(b"\xff\xff".to_vec(), vec![3]).unwrap();
    Run::write_delta(&delta, &t, cut).unwrap();
    Run::write(&full, &t).unwrap();
    let mut runs = RunSet::open([base, delta]).unwrap();
    let mut reference = Run::open(full).unwrap();
    for at in 0..=t.snapshot() {
        for prefix in [&b""[..], b"a\xff", b"missing", b"\xff", b"\xff\xff"] {
            let actual = runs
                .scan_prefix_at(prefix, at)
                .unwrap()
                .collect::<std::io::Result<Vec<_>>>()
                .unwrap();
            let expected = reference
                .scan_prefix_at(prefix, at)
                .unwrap()
                .collect::<std::io::Result<Vec<_>>>()
                .unwrap();
            assert_eq!(actual, expected, "prefix={prefix:?} at={at}");
        }
    }
    assert!(runs.scan_prefix_at(b"", t.snapshot() + 1).is_err());
}
