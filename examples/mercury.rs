//! cargo run --example mercury -- path/to/fills.csv
//! One synthetic export per log. Sequence numbers are file-local.
use std::io::{BufRead, BufReader};
use stratadb::{
    replay,
    wal::{encode, Record},
};

const HEADER: &str = "regime,seed,policy,time_ns,quantity,price,liquidity,fill_sequence";

fn import(input: impl BufRead) -> Result<Vec<u8>, String> {
    let mut lines = input.lines();
    if lines
        .next()
        .transpose()
        .map_err(|e| e.to_string())?
        .as_deref()
        != Some(HEADER)
    {
        return Err("expected Mercury fills with fill_sequence".into());
    }
    let mut log = Vec::new();
    for (i, line) in lines.enumerate() {
        let line = line.map_err(|e| e.to_string())?;
        let sequence = i as u64 + 1;
        // Mercury exports unquoted fields and integer ticks.
        let fields: Vec<_> = line.split(',').collect();
        let [regime, seed, policy, time, quantity, price, side, seq] = fields.as_slice() else {
            return Err(format!("invalid columns at record {sequence}"));
        };
        if seq.parse::<u64>() != Ok(sequence) {
            return Err(format!("expected fill sequence {sequence}"));
        }
        if regime.is_empty()
            || policy.is_empty()
            || seed.parse::<u64>().is_err()
            || time.parse::<u64>().is_err()
            || quantity.parse::<u64>().unwrap_or(0) == 0
            || price.parse::<i64>().is_err()
            || !matches!(*side, "maker" | "taker")
        {
            return Err(format!("invalid fill at record {sequence}"));
        }
        log.extend(
            encode(&Record {
                sequence,
                key: sequence.to_be_bytes().to_vec(),
                value: Some(line.into_bytes()),
            })
            .map_err(|e| format!("encoding record {sequence}: {e:?}"))?,
        );
    }
    Ok(log)
}

fn main() -> Result<(), String> {
    let path = std::env::args().nth(1).ok_or("expected a fills.csv path")?;
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let log = import(BufReader::new(file))?;
    let table = replay(&log).map_err(|e| format!("{e:?}"))?;
    println!(
        "{} fills replayed from {} WAL bytes",
        table.snapshot(),
        log.len()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(second: u64) -> String {
        format!(
            "{HEADER}\nbaseline,7,twap,0,500,-1,maker,1\nbaseline,7,twap,0,500,-1,maker,{second}\n"
        )
    }
    #[test]
    fn tied_fills_remain_distinct_at_each_snapshot() {
        let log = import(sample(2).as_bytes()).unwrap();
        let db = replay(&log).unwrap();
        let second = 2u64.to_be_bytes();
        assert_eq!(db.get_at(&second, 1).unwrap(), None);
        assert_eq!(
            db.get_at(&second, 2).unwrap().unwrap(),
            b"baseline,7,twap,0,500,-1,maker,2"
        );
        assert!(db.get_at(&1u64.to_be_bytes(), 2).unwrap().is_some());
    }
    #[test]
    fn rejects_duplicate_and_missing_sequences() {
        for n in [1, 3] {
            assert!(import(sample(n).as_bytes()).is_err());
        }
    }
}
