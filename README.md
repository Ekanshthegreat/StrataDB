# StrataDB

A Rust storage-engine project. The first increment implements a versioned,
ordered memtable with byte keys, tombstones and reads at a sequence watermark.
It is in-memory only. It is not yet a persistent database or a transaction engine.

```sh
cargo test --offline
cargo clippy --offline --all-targets -- -D warnings
```

`put` and `delete` append monotonically numbered versions. `get_at` and
`scan_at` select the latest version visible at that watermark. A tombstone
hides the key without deleting history needed by an older read. Scans use
bytewise ordering and a half-open range. Watermarks are local to one memtable.

The next layer is a framed, checksummed write-ahead log and restart replay.
[Milestones and evidence](docs/engineering/ROADMAP.md).
