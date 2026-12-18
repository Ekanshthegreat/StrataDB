//! One command per process so each invocation exercises recovery.
use std::{
    env,
    error::Error,
    io::{self, Write},
    process::ExitCode,
};
use stratadb::{journal::Journal, MemTable};

const USAGE: &str = "Usage: strata FILE COMMAND
  init
  put KEY VALUE
  delete KEY
  get KEY [--at SEQUENCE]
  scan START END [--at SEQUENCE]    (end excluded)
  inspect";

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn snapshot(table: &MemTable, flags: &[&str]) -> Result<u64> {
    match flags {
        [] => Ok(table.snapshot()),
        ["--at", number] => {
            let sequence = number.parse::<u64>()?;
            if sequence > table.snapshot() {
                return Err(format!("latest sequence is {}", table.snapshot()).into());
            }
            Ok(sequence)
        }
        _ => Err(USAGE.into()),
    }
}

// Keep binary keys and values on one line without losing non-UTF-8 bytes.
fn quoted(bytes: &[u8]) -> String {
    format!("\"{}\"", bytes.escape_ascii())
}

fn run(args: &[&str], mut out: impl Write) -> Result<()> {
    match args {
        ["--help" | "-h"] => writeln!(out, "{USAGE}")?,
        [path, "init"] => {
            Journal::create(path)?;
            writeln!(out, "sequence 0")?;
        }
        [path, "put", key, value] => {
            let seq = Journal::open(path)?
                .append(key.as_bytes().to_vec(), Some(value.as_bytes().to_vec()))?;
            writeln!(out, "sequence {seq}")?;
        }
        [path, "delete", key] => {
            let seq = Journal::open(path)?.append(key.as_bytes().to_vec(), None)?;
            writeln!(out, "sequence {seq}")?;
        }
        [path, "inspect"] => {
            let table = Journal::read(path)?;
            writeln!(out, "verified {} records", table.snapshot())?;
        }
        [path, "get", key, flags @ ..] => {
            let table = Journal::read(path)?;
            let at = snapshot(&table, flags)?;
            match table
                .get_at(key.as_bytes(), at)
                .map_err(|_| "invalid snapshot")?
            {
                Some(value) => writeln!(out, "{}", quoted(value))?,
                None => writeln!(out, "absent")?,
            }
        }
        [path, "scan", start, end, flags @ ..] => {
            let table = Journal::read(path)?;
            let at = snapshot(&table, flags)?;
            let rows = table
                .scan_at(start.as_bytes(), end.as_bytes(), at)
                .map_err(|_| "invalid scan range")?;
            for (key, value) in rows {
                writeln!(out, "{} {}", quoted(key), quoted(value))?;
            }
        }
        _ => return Err(USAGE.into()),
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let Some(words) = args.iter().map(|s| s.to_str()).collect::<Option<Vec<_>>>() else {
        eprintln!("strata: expected UTF-8 arguments");
        return ExitCode::FAILURE;
    };
    match run(&words, io::stdout().lock()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("strata: {err}");
            ExitCode::FAILURE
        }
    }
}
