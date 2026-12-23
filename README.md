# StrataDB

A Rust storage engine for reading earlier versions of a key. A single writer syncs each change to disk and rebuilds the in-memory history on restart.

[Interactive example](https://ekanshthegreat.github.io/StrataDB/) · [Memtable](src/lib.rs) · [WAL format](docs/WAL.md) · [Roadmap](docs/engineering/ROADMAP.md) · [CI](https://github.com/Ekanshthegreat/StrataDB/actions/workflows/check.yml)

[Trade replay example](examples/quotes/README.md) · Check historical bids against DuckDB and Parquet after late quotes, corrections and withdrawals.

## Replay a price change

From this checkout, install the local CLI and choose a new file.

```sh
cargo install --path . --locked --bin strata
strata quotes.wal init
strata quotes.wal put AAPL 245.30
strata quotes.wal put AAPL 246.10
strata quotes.wal delete AAPL
strata quotes.wal get AAPL               # absent
strata quotes.wal get AAPL --at 1        # "245.30"
strata quotes.wal scan A B --at 2        # "AAPL" "246.10"
strata quotes.wal inspect                # verified 3 records
```

Reads validate the whole log. `get` keeps only the last matching value while `scan` rebuilds the table. Reads use a shared lock. A busy writer
or damaged record stops the command. Arguments are UTF-8, output escapes
binary bytes, and scans exclude the upper bound. Use the Rust API for batches.

## What survives a delete?

![At sequence one the key holds 42, at two it holds 55, and at three it is deleted. A read at two still returns 55.](docs/snapshots.svg)

A `BTreeMap` keeps keys in byte order. Each key owns an append-only list of versions.
A read binary-searches for the last version at or before its snapshot.
A delete writes a tombstone, so older snapshots still work.

## Run the checks

Rust 1.82+

```sh
cargo fetch --locked
cargo test --offline
cargo clippy --offline --all-targets -- -D warnings
```

The tests compare snapshot reads with an independent command history.
The [write-ahead log codec](src/wal.rs) checks record lengths and checksums.
Full-log replay rebuilds history from bytes and rejects gaps or torn records.
The [restart test](tests/restart.rs) follows a key across two processes and checks that damaged files stay untouched.

[MIT](LICENSE)
