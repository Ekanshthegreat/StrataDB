# What was the bid when the trade arrived?

Run from the repository root with a fresh path. The example syncs each row
to the journal and checks every trade again after reopening it.

```sh
cargo run --locked --example quotes -- "$(mktemp -d)/session.wal" < examples/quotes/session.tsv
```

| Arrival | What changed | Bid at exchange time 102 |
| --- | --- | ---: |
| 2 | Trade after the initial quote | 42 |
| 4 | Late quote for time 101 arrived | 43 |
| 6 | Price corrected | 44 |
| 8 | Late quote withdrawn | 42 |
| 9 | Trade in a different symbol | NA |

Each TSV row contains an event type, uppercase symbol, exchange timestamp,
source ID and integer price in ticks. Row number defines arrival order.
A quote (`Q`) replaces the same symbol, timestamp and source ID. A deletion
(`D`) withdraws that quote and ignores the price. A trade (`T`) looks up the
latest visible bid at or before its timestamp. Higher source IDs win ties.
This is a single-session bid history, not an exchange order book.

## Independent check

```sh
python3 -m venv /tmp/strata-check
/tmp/strata-check/bin/python -m pip install duckdb==1.4.4
/tmp/strata-check/bin/python examples/quotes/check.py
```

The check writes a separate Parquet copy of the input, then compares the
[SQL result](reference.sql) to the Rust output for every trade. Both the
small session and a seeded 1,000-event fixture run in CI. The SQL query
materializes candidate pairs as a correctness check. Its runtime says
nothing about StrataDB throughput.

### Replay in Mercury

Append `--snapshots` after the new journal path to export a tab-separated
bid at each trade arrival. Rows follow journal sequence, even when exchange
timestamps arrive out of order. `NA` means there was no visible bid.
No sizes or fills are inferred.

```sh
cargo run --quiet --example quotes -- "$(mktemp -d)/session.wal" --snapshots \
  < examples/quotes/session.tsv > bids.tsv
```
