# Progress

## December 14, 2026

- Started a separate local Rust repository on `storage-core`. The existing
  database learning notes and their uncommitted changes are untouched.
- Added an ordered versioned memtable, tombstones, watermark reads and half-open
  scans. Sequence exhaustion and future reads return explicit errors.
- Four tests pass, including 1,000 seeded writes with reads compared against an
  independent command log at historical watermarks. cargo fmt and clippy with
  warnings denied pass on Rust/Cargo 1.82.0. No external crate dependencies.
- This is in-memory, single-writer history. No WAL, SSTables, compaction, lifetime
  reclamation or multi-key transaction isolation is claimed.
- Next: framed/checksummed WAL with explicit incomplete-tail and write-failure
  policy. See [ROADMAP.md](ROADMAP.md). CI configuration is included but has not
  run on a remote host; no GitHub repository has been created or published.

### Bounded WAL codec

- Added versioned put/delete framing with explicit little-endian fields, bounded
  lengths and independent header/record CRC-32. A flipped plausible length is
  detected before it can be treated as a torn payload.
- Nine tests pass (0.21 s); fmt and clippy with warnings denied also pass. Codec
  tests cover every truncated prefix, payload damage, invalid headers, exact size
  limits, empty values, byte order and concatenated-record prefix consumption.
- This is a record format only: no file append/fsync, durable acknowledgment,
  writer lock, SSTable or q IPC path is implemented. Next: append/replay policy.
