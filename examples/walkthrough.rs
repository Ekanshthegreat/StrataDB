//! Render each WAL record alongside its replayed snapshot.
use std::fmt::Write;
use stratadb::{
    replay,
    wal::{encode, Record},
    ReplayError,
};

fn main() {
    let mut log = Vec::new();
    let (mut buttons, mut ticks, mut details) = (String::new(), String::new(), String::new());
    let mut queries = String::new();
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
        let op = if result.is_some() {
            format!("put {value}")
        } else {
            "delete".into()
        };
        let active = sequence == 2;
        let width = 100.0 * range.len() as f64 / log.len() as f64;
        write!(buttons,r#"<button style="width:{width}%" aria-controls="r{sequence}" aria-pressed="{active}">{sequence}. {op}</button>"#).unwrap();
        write!(ticks, "<span>{}</span>", range.start).unwrap();
        let hidden = if active { "" } else { "hidden" };
        let reply = result
            .map(|_| format!("{value:?}"))
            .unwrap_or_else(|| "absent".into());
        write!(
            queries,
            r#"<pre id="query{sequence}" {hidden}>strata demo.wal get price --at {sequence}
{reply}</pre>"#
        )
        .unwrap();
        write!(details, r#"<section id="r{sequence}" {hidden}><pre>"#).unwrap();
        for (row, chunk) in log[range.clone()].chunks(8).enumerate() {
            write!(details, "{:04x}   ", range.start + row * 8).unwrap();
            for (col, byte) in chunk.iter().enumerate() {
                let offset = row * 8 + col;
                if (28..range.len() - 4).contains(&offset) {
                    write!(details, "<mark>{byte:02x}</mark> ").unwrap();
                } else {
                    write!(details, "{byte:02x} ").unwrap();
                }
            }
            details.push('\n');
        }
        let note=match sequence {
            1=>"The first version still holds 42. Later writes do not change this snapshot.",
            2=>"The key occupies five bytes. The next two bytes, 35 35 in hex, encode the ASCII digits of 55.",
            _=>"A delete stores the key with no value. The record is two bytes shorter and hides both earlier values from new reads.",
        };
        write!(details,r#"</pre><aside><output>get_at("price", {sequence}) → {value}</output><p>{note}</p><p>Record {sequence} &middot; {} bytes</p></aside></section>"#,range.len()).unwrap();
    }
    write!(ticks, "<span>{}</span>", log.len()).unwrap();
    assert_eq!(table.get_at(b"price", 2).unwrap(), Some(&b"55"[..]));
    assert_eq!(table.get_at(b"price", 3).unwrap(), None);
    log.pop();
    assert!(matches!(replay(&log), Err(ReplayError::Incomplete)));
    print!(
        "{}",
        include_str!("../website/index.html")
            .replace("@BUTTONS@", &buttons)
            .replace("@TICKS@", &ticks)
            .replace("@DETAILS@", &details)
            .replace("@QUERIES@", &queries)
    );
}
