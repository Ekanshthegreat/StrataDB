//! Match each trade to the bid visible when that trade arrived.
use std::{
    env,
    error::Error,
    io::{self, BufRead},
};
use stratadb::{journal::Journal, MemTable};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn key(kind: u8, symbol: &str, time: u64, source: u64) -> Vec<u8> {
    let mut bytes = vec![kind];
    bytes.extend(symbol.as_bytes());
    bytes.push(0); // keep symbols like A and AA in disjoint ranges
    bytes.extend(time.to_be_bytes());
    bytes.extend(source.to_be_bytes());
    bytes
}

struct Trade {
    symbol: String,
    time: u64,
    snapshot: u64,
    bid: Option<i64>,
}

fn bid(table: &MemTable, symbol: &str, time: u64, at: u64) -> Result<Option<i64>> {
    let row = table
        .last_at(
            &key(b'Q', symbol, 0, 0),
            &key(b'Q', symbol, time, u64::MAX),
            at,
        )
        .map_err(|_| "invalid quote bounds or snapshot")?;
    match row {
        Some((_, value)) => Ok(Some(i64::from_be_bytes(value.try_into()?))),
        None => Ok(None),
    }
}

fn ingest(log: &mut Journal, input: impl BufRead) -> Result<Vec<Trade>> {
    let mut trades = Vec::new();
    for line in input.lines() {
        let line = line?;
        let fields: Vec<_> = line.split('\t').collect();
        let [kind, symbol, time, source, price] = fields.as_slice() else {
            return Err("expected kind, symbol, exchange time, source ID, ticks".into());
        };
        if symbol.is_empty() || !symbol.bytes().all(|b| b.is_ascii_uppercase()) {
            return Err("expected uppercase ASCII symbol".into());
        }
        let time = time.parse()?;
        let source = source.parse()?;
        let price: i64 = price.parse()?;
        let tag = match *kind {
            "Q" | "D" => b'Q',
            "T" => b'T',
            _ => return Err("unknown event kind".into()),
        };
        let value = (*kind != "D").then(|| price.to_be_bytes().to_vec());
        let snapshot = log.append(key(tag, symbol, time, source), value)?;
        if tag == b'T' {
            trades.push(Trade {
                symbol: symbol.to_string(),
                time,
                snapshot,
                bid: bid(log.table(), symbol, time, snapshot)?,
            });
        }
    }
    Ok(trades)
}

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let path = args.next().ok_or("provide a new journal path")?;
    let export = match args.next() {
        None => false,
        Some(flag) if flag == "--snapshots" && args.next().is_none() => true,
        _ => return Err("usage: quotes JOURNAL [--snapshots]".into()),
    };
    let trades = ingest(&mut Journal::create(&path)?, io::stdin().lock())?;
    let recovered = Journal::read(path)?;
    if export {
        println!("snapshot\tsymbol\texchange_time\tbid_ticks");
    }
    for trade in trades {
        let restored = bid(&recovered, &trade.symbol, trade.time, trade.snapshot)?;
        if restored != trade.bid {
            return Err(format!("replay mismatch at {}", trade.snapshot).into());
        }
        let ticks = restored.map_or_else(|| "NA".to_string(), |v| v.to_string());
        if export {
            println!(
                "{}\t{}\t{}\t{}",
                trade.snapshot, trade.symbol, trade.time, ticks
            );
        } else {
            println!("{}\t{}", trade.snapshot, ticks);
        }
    }
    Ok(())
}
