use stratadb::{Error, MemTable};

#[test]
fn respects_both_bounds_and_skips_invisible_versions() {
    let mut db = MemTable::default();
    for key in [b"a", b"b", b"c", b"d"] {
        db.put(key.to_vec(), vec![]).unwrap();
    }
    db.delete(b"c".to_vec()).unwrap();
    assert_eq!(db.last_at(b"b", b"c", 1), Ok(None));
    for (at, key) in [(2, b"b"), (3, b"c"), (4, b"c"), (5, b"b")] {
        assert_eq!(db.last_at(b"b", b"c", at).unwrap().unwrap().0, key);
    }
    assert_eq!(db.last_at(b"c", b"c", 5), Ok(None));
    assert_eq!(db.last_at(b"c", b"b", 5), Err(Error::InvalidRange));
    assert_eq!(db.last_at(b"a", b"d", 6), Err(Error::FutureSnapshot));
}
