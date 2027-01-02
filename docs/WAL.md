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

## Restart

[Journal](../src/journal.rs) owns the file and the memtable. Callers get a
shared reference to the table so they cannot bypass the log with a direct put.

```text
append   validate → write frame → sync_data → publish in memory → return sequence
open     lock file → replay consecutive frames from 1 → resume at snapshot + 1
```

The lock lasts until the file closes. A second writer could otherwise read the
same last sequence and assign the same number to a different update. All
writers must respect the lock and leave the file in place.

If a write or sync fails, the writer refuses further appends. A complete frame
can survive even when the caller never received a reply. Reopen to inspect
the recovered state before retrying. A partial frame, checksum mismatch or
sequence gap stops recovery without trimming any bytes.

Run `cargo test --test restart`. One process writes a bid at 1. A child
deletes it at 2 and exits without cleanup. The parent reopens the log,
reads both snapshots and writes an empty value at 3.

This exercises process exit. Power loss and directory entry durability are
outside the test. Replay scans the entire file and retains every version.

## Measuring inspection memory

Build the release CLI and run this from the repository root on macOS.

```sh
cargo build --release --locked --bin strata
log=$(mktemp)
python3 scripts/inspect_fixture.py > "$log"
/usr/bin/time -l target/release/strata "$log" inspect
```

The fixture writes 500,000 versions of one key with eight-byte values.
Across three alternating runs per binary on one Mac, median peak RSS was
27,869,184 bytes at c28986a and 1,622,016 bytes with streaming verification.
Both binaries reported 500,000 records. Inspection still reads the entire
file. Range scans still build the in-memory history. Point reads retain only the matching value.

### Incremental immutable runs

Write a full base with `Run::write`. After more mutations to the same
cumulative memtable, call `Run::write_delta(path, &table, previous_snapshot)`.
A delta stores STD1, the ending sequence and the excluded base sequence
(both little-endian u64), then sorted WAL frames for that interval.

Open files oldest first with `RunSet::open`. The reader rejects gaps and
overlaps but cannot detect files from different databases with compatible
sequence numbers. Point and range reads keep deletes visible to the merge.
On Unix, `compact(directory)` installs a complete STR1 file as `current.run`.
It preserves historical snapshots, including tombstones. Reopen that file
alone before appending new deltas. No automatic file discovery, WAL truncation
or removal of obsolete versions occurs.
