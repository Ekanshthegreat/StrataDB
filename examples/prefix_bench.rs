//! Compare two ways to get the last 16 visible quotes from one immutable run.
use std::{collections::VecDeque, fs, hint::black_box, io, time::Instant};
use stratadb::{run::Run, MemTable};

const LIMIT: usize = 16;
const PREFIX: &[u8] = b"bid/";
type Rows = Vec<(Vec<u8>, Vec<u8>)>;

fn latest(run: &mut Run, at: u64, reverse: bool) -> io::Result<Rows> {
    if reverse {
        return run
            .scan_prefix_rev_at(PREFIX, at)?
            .take(LIMIT)
            .map(|row| row.map(|(k, v)| (k.to_vec(), v)))
            .collect();
    }
    let mut tail = VecDeque::with_capacity(LIMIT);
    for row in run.scan_prefix_at(PREFIX, at)? {
        let (key, value) = row?;
        if tail.len() == LIMIT {
            tail.pop_front();
        }
        tail.push_back((key, value));
    }
    Ok(tail
        .into_iter()
        .rev()
        .map(|(k, v)| (k.to_vec(), v))
        .collect())
}

fn measure(run: &mut Run, at: u64, reverse: bool) -> io::Result<u128> {
    let batch = if reverse { 100 } else { 1 };
    let start = Instant::now();
    for _ in 0..batch {
        black_box(latest(run, at, reverse)?);
    }
    Ok(start.elapsed().as_nanos() / batch)
}

fn main() -> io::Result<()> {
    let mut table = MemTable::default();
    let key = |i: u32| [PREFIX, &i.to_be_bytes()].concat();
    for i in 0..10_000 {
        table.put(key(i), i.to_be_bytes().to_vec()).unwrap();
    }
    let before = table.snapshot();
    for i in 9_990..10_000 {
        table.delete(key(i)).unwrap();
    }
    let path = std::env::temp_dir().join(format!("strata-bench-{}.run", std::process::id()));
    Run::write(&path, &table)?;
    let mut run = Run::open(&path)?;
    println!("snapshot,forward_ns,reverse_ns");
    for (at, last) in [(before, 9999), (table.snapshot(), 9989)] {
        let expected: Rows = (0..LIMIT as u32)
            .map(|i| {
                let id = last - i;
                (key(id), id.to_be_bytes().to_vec())
            })
            .collect();
        for reverse in [false, true] {
            assert_eq!(latest(&mut run, at, reverse)?, expected);
        }
        for i in 0..7 {
            let mut ns = [0; 2];
            for reverse in [i % 2 == 0, i % 2 != 0] {
                ns[reverse as usize] = measure(&mut run, at, reverse)?;
            }
            println!("{at},{},{}", ns[0], ns[1]);
        }
    }
    drop(run);
    fs::remove_file(path)
}
