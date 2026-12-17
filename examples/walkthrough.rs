//! Generate the manual's worked example from the public Rust API.
use std::fmt::Write;
use stratadb::{
    replay,
    wal::{encode, Record},
    ReplayError,
};

fn main() {
    let mut log = Vec::new();
    let mut trace = String::new();
    let mut ranges = Vec::new();
    for (i, value) in [Some(b"42"), Some(b"55"), None].into_iter().enumerate() {
        let sequence = i as u64 + 1;
        let frame = encode(&Record {
            sequence,
            key: b"price".to_vec(),
            value: value.map(|v| v.to_vec()),
        })
        .unwrap();
        ranges.push(log.len()..log.len() + frame.len());
        log.extend(frame);
    }
    let table = replay(&log).unwrap();
    for (i, range) in ranges.iter().enumerate() {
        let sequence = i as u64 + 1;
        let result = table.get_at(b"price", sequence).unwrap();
        let value = result
            .map(|v| std::str::from_utf8(v).unwrap())
            .unwrap_or("absent");
        writeln!(
            trace,
            "{sequence:>3}       {:>3}..{:<3}      {value}",
            range.start, range.end
        )
        .unwrap();
    }
    assert_eq!(table.get_at(b"price", 2).unwrap(), Some(&b"55"[..]));
    assert_eq!(table.get_at(b"price", 3).unwrap(), None);
    let mut dump = String::new();
    let frame = &log[ranges[1].clone()];
    for (i, chunk) in frame.chunks(8).enumerate() {
        write!(dump, "{:04x}   ", i * 8).unwrap();
        for byte in chunk {
            write!(dump, "{byte:02x} ").unwrap();
        }
        dump.push('\n');
    }
    log.pop();
    assert!(matches!(replay(&log), Err(ReplayError::Incomplete)));
    print!(
        "{}",
        include_str!("../website/index.html")
            .replace("@TRACE@", trace.trim_end())
            .replace("@DUMP@", dump.trim_end())
    );
}
