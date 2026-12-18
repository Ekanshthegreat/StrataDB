# Point-in-time market data replay

Goal: reproduce the quotes available to a strategy at a given decision, including
after a restart. Keep the Rust byte-key engine independent of the market schema.

Track the numbered storage milestones below alongside the [market data and performance experiments](EXPERIMENTS.md).
Start correctness checks and timing baselines with the first fixture. Each experiment has a prerequisite and a result to publish.

## First demonstration

A trade occurs at exchange time 102. Which bid was available when the trade arrived?

| Ingest sequence | Exchange time | Input | Bid visible for the trade |
| --- | --- | --- | --- |
| 1 | 100 | Quote A, bid 42 | — |
| 2 | 102 | Trade T | 42 |
| 3 | 101 | Late quote B, bid 43 | 43 |
| 4 | 101 | Correct B to 44 | 44 |
| 5 | 101 | Retract B | 42 |

Re-querying at snapshot 2 must always return 42. Joining by exchange time
alone leaks later information. Test the same five answers before and after replay.
Use integer ticks throughout. Times above are synthetic, in a single session.

## First release

1. **Recovery.** Build on the memtable and framed WAL. Connect append, sync,
   publication and exclusive reopen in one writer. Reject corruption and sequence
   gaps. Crash before and after sync and verify every acknowledged record survives.
   Report unacknowledged records separately. Never resume behind a torn tail.
2. **Market adapter.** Start with a small checked-in synthetic fixture. Encode
   session, symbol, exchange nanoseconds, source sequence and stable event ID in
   byte-sortable keys. Keep ingest sequence as the snapshot watermark. Resolve
   corrections at the original key. Restrict v1 corrections to price and size.
   Reject conflicting duplicates and skip identical retransmissions on replay.
   Test equal timestamps, multiple symbols, missing quotes and session boundaries.
3. **Independent check.** Export the raw append history as Parquet via Arrow
   batches in an optional adapter. In DuckDB, filter by watermark, resolve the
   latest revision per ID, then drop tombstones. Break timestamp ties by source
   sequence before an as-of join. Compare matched IDs and integer prices to Rust
   and hand-written expectations. Keep this check independent of Rust query output.
   Provide one command to run the fixture, restart and compare both paths.

## Storage work after the demonstration

4. **Immutable SSTables.** Sorted versioned records, block index and footer;
   validate corruption and range boundaries. Flush to a temporary file, sync,
   atomically install through a manifest, then retire covered WAL segments.
5. **MVCC across layers.** Merge memtable/SSTable reads by key and descending
   sequence. Track snapshot lifetime before reclaiming versions or tombstones.
   Snapshot reads do not imply serializable multi-key transactions.
6. **Compaction.** Begin with synchronous sorted merges, test overlapping ranges
   and delete visibility, then publish background results atomically. Inject
   failures before/after file and manifest publication and reopen every case.
7. **Read optimization.** Add Bloom filters, then a bounded block cache. Count
   physical SSTable block reads, hits/misses, false positives and compaction cost.
   Compare the same seeded workload with each feature disabled and enabled; state
   cache warmth, key distribution, value size and database size.
8. **Bound resource use.** Memtable flush threshold, cache capacity, compaction
   backlog and write-pressure policy. Run concurrent readers with a single writer
   only after lifetime and publication contracts are tested.

## Evidence to publish

- Report mismatches by event ID on the fixture and seeded replay. Add a documented
  public feed sample after the fixture passes. Record source, checksum and coverage.
- At 100k and 1M generated events, report ingest events/s, restart time, peak RSS,
  disk bytes and as-of query latency. Include hardware, compiler, seed, repetitions,
  sync policy and raw results. Label synthetic results. Compare indexed reads
  against a linear scan with identical visibility semantics.
- Planned kdb+/q adapter: send bounded batches over IPC, retry across disconnects,
  deduplicate by source identity and compare as-of joins and VWAP with the same
  reference. Publish q results only after running q. Keep the Rust build standalone.
