# Experimental WAL record format

The codec is implemented in `src/wal.rs`; it does not write files or acknowledge
durable updates. All multibyte numbers are little-endian.

| Offset | Bytes | Field |
| --- | --- | --- |
| 0 | 4 | Magic STWL |
| 4 | 1 | Version 1 |
| 5 | 1 | Kind: 1 put, 2 delete |
| 6 | 2 | Reserved zero |
| 8 | 8 | Nonzero sequence |
| 16 | 4 | Key length, at most 64 KiB |
| 20 | 4 | Value length, at most 1 MiB; zero for delete |
| 24 | 4 | IEEE CRC-32 of bytes 0..24 |
| 28 | variable | Key, then value |
| end | 4 | IEEE CRC-32 of the full header and payload |

An empty put differs from a delete by kind. Header CRC protects plausible but
corrupted lengths from masquerading as a torn payload. Lengths are bounded
before payload copies. A complete record returns the consumed prefix length;
the caller handles concatenated records. Short prefixes return Incomplete.

Incomplete is not permission to skip bytes or append after an ignored tail. The
file layer must define locking, fsync/ack ordering, incomplete-tail repair and
writer poisoning after failed I/O. CRC detects accidental corruption, not
malicious changes. No crash durability exists yet; the memtable remains in RAM.

Tests cover standard CRC test data, byte order, put/delete/empty values, every
truncated prefix, payload/checksum damage, bounded headers and exact size limits.
Next: a single-writer append/replay layer and actual I/O failure injection.
