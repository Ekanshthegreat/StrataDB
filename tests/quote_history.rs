use stratadb::{
    replay,
    wal::{encode, Record},
    MemTable,
};

// One session. The source ID breaks ties at the same exchange timestamp.
fn quote(symbol: u8, time: u64, id: u64) -> Vec<u8> {
    let mut key = vec![b'Q', symbol];
    key.extend(time.to_be_bytes());
    key.extend(id.to_be_bytes());
    key
}

fn bid(db: &MemTable, symbol: u8, time: u64, at: u64) -> Option<i64> {
    db.last_at(&quote(symbol, 0, 0), &quote(symbol, time, u64::MAX), at)
        .unwrap()
        .map(|(_, bytes)| i64::from_be_bytes(bytes.try_into().unwrap()))
}

#[test]
fn later_corrections_do_not_change_the_trade_snapshot() {
    let mut db = MemTable::default();
    let mut log = Vec::new();
    let late = quote(b'A', 101, 2);
    let events = [
        (quote(b'A', 100, 1), Some(42_i64)),
        (b"trade:A:102".to_vec(), Some(45)),
        (late.clone(), Some(43)),
        (late.clone(), Some(44)),
        (late, None),
    ];
    for (key, price) in events {
        let value = price.map(|p| p.to_be_bytes().to_vec());
        let sequence = match &value {
            Some(bytes) => db.put(key.clone(), bytes.clone()),
            None => db.delete(key.clone()),
        }
        .unwrap();
        log.extend(
            encode(&Record {
                sequence,
                key,
                value,
            })
            .unwrap(),
        );
    }
    let restored = replay(&log).unwrap();
    for table in [&db, &restored] {
        for (at, expected) in [(1, 42), (2, 42), (3, 43), (4, 44), (5, 42)] {
            assert_eq!(bid(table, b'A', 102, at), Some(expected));
        }
    }
}

#[test]
fn ties_use_source_order_without_crossing_symbol_or_time_bounds() {
    let mut db = MemTable::default();
    for (symbol, time, id, price) in [
        (b'A', 255, 2, 41_i64),
        (b'A', 255, 1, 40),
        (b'A', 256, 3, 42),
    ] {
        db.put(quote(symbol, time, id), price.to_be_bytes().to_vec())
            .unwrap();
    }
    assert_eq!(bid(&db, b'A', 255, 3), Some(41));
    assert_eq!(bid(&db, b'A', 254, 3), None);
    assert_eq!(bid(&db, b'B', 255, 3), None);
}
