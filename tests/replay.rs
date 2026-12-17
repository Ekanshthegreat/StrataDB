use stratadb::{
    replay,
    wal::{encode, Record},
    ReplayError,
};

fn frame(sequence: u64, value: Option<Vec<u8>>) -> Vec<u8> {
    encode(&Record {
        sequence,
        key: b"k".to_vec(),
        value,
    })
    .unwrap()
}

#[test]
fn rebuilds_history_and_rejects_damaged_or_reordered_logs() {
    let put = frame(1, Some(vec![42]));
    let mut log = [put.clone(), frame(2, None)].concat();
    let table = replay(&log).unwrap();
    assert_eq!(table.get_at(b"k", 1).unwrap(), Some(&[42][..]));
    assert_eq!(table.get_at(b"k", 2).unwrap(), None);
    for seq in [1, 3] {
        assert!(matches!(
            replay(&[put.clone(), frame(seq, None)].concat()),
            Err(ReplayError::Sequence)
        ));
    }
    assert!(matches!(
        replay(&log[..log.len() - 1]),
        Err(ReplayError::Incomplete)
    ));
    *log.last_mut().unwrap() ^= 1;
    assert!(matches!(replay(&log), Err(ReplayError::Corrupt(_))));
}
