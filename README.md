# StrataDB

A Rust storage engine for reading earlier versions of a key. The current implementation keeps history in memory.

[Interactive example](https://ekanshthegreat.github.io/StrataDB/) · [Memtable](src/lib.rs) · [WAL format](docs/WAL.md) · [Roadmap](docs/engineering/ROADMAP.md) · [CI](https://github.com/Ekanshthegreat/StrataDB/actions/workflows/check.yml)

## What survives a delete?

![At sequence one the key holds 42, at two it holds 55, and at three it is deleted. A read at two still returns 55.](docs/snapshots.svg)

A `BTreeMap` keeps keys in byte order. Each key owns an append-only list of versions.
A read binary-searches for the last version at or before its snapshot.
A delete writes a tombstone, so older snapshots still work.

## Run the checks

Rust 1.82+ · no external crates

```sh
cargo test --offline
cargo clippy --offline --all-targets -- -D warnings
```

The tests compare snapshot reads with an independent command history.
The [write-ahead log codec](src/wal.rs) checks record lengths and checksums.
Full-log replay rebuilds history from bytes and rejects gaps or torn records.
[Journal](src/journal.rs) creates new logs and syncs each append. Existing logs support replay only.

[MIT](LICENSE)
