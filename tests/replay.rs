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

#[test]
fn reads_across_one_byte_buffers() {
    let log = [frame(1, Some(vec![7; 500])), frame(2, None)].concat();
    let table =
        stratadb::replay_reader(std::io::BufReader::with_capacity(1, log.as_slice())).unwrap();
    assert_eq!(table.get_at(b"k", 1).unwrap().unwrap().len(), 500);
    assert_eq!(table.get_at(b"k", 2).unwrap(), None);
}

#[test]
fn only_record_boundaries_allow_eof() {
    let first = frame(1, None);
    let second = frame(2, Some(vec![1]));
    let log = [first.clone(), second].concat();
    assert_eq!(replay(&[]).unwrap().snapshot(), 0);
    assert_eq!(replay(&first).unwrap().snapshot(), 1);
    for end in first.len() + 1..log.len() {
        assert!(matches!(replay(&log[..end]), Err(ReplayError::Incomplete)));
    }
}

#[test]
fn io_failure_after_a_record_is_not_clean_eof() {
    use std::io::{self, Read};
    struct Broken;
    impl Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::ErrorKind::PermissionDenied.into())
        }
    }
    let bytes = frame(1, None);
    let input = io::BufReader::new(bytes.as_slice().chain(Broken));
    assert!(matches!(
        stratadb::replay_reader(input),
        Err(ReplayError::Io(io::ErrorKind::PermissionDenied))
    ));
}
