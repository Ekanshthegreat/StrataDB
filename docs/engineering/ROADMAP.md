# Storage-engine milestones

Start from a byte-key Rust library, not a SQL server or distributed database.
The learning notes remain in the separate database_systems_engineering folder.

## Ordered increments

1. **Versioned memtable.** Ordered byte keys; monotonic sequence numbers;
   tombstones; reads and half-open scans at a watermark. Check overwrites,
   delete/reinsert, boundaries and a seeded independent command log. Current step.
2. **Framed WAL.** Versioned record header, bounded key/value lengths, sequence and
   checksum. Append and sync before acknowledging a durable write. Test truncated
   tails, bad checksums, invalid lengths and write/sync failures. Decide explicitly
   whether a failed write poisons the writer; never append behind an ignored tail.
3. **Open/replay.** Exclusive writer lock; rebuild the memtable and sequence from
   valid records. Define initialization and directory-fsync assumptions. Restart
   tests must distinguish acknowledged writes from unacknowledged partial writes.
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
9. **Release evidence.** CLI example, persistent restart demo, randomized reference
   tests, fault-injection results and a reproducible block-read study.

## Measurement rule

The resume's 60% fewer block reads is an invented example, not a target to force.
Accept the measured result and explain its workload. First support put/get/delete/
scan; Raft, SQL, networking and async runtimes are outside this storage milestone.

## Current increment

Version history uses BTreeMap<Vec<u8>, Vec<Version>>. Keys are ordered for scans;
versions retain earlier values for watermark reads. A visible tombstone stops the
search, so an older value cannot reappear after deletion. Watermarks belong to one
instance; history has no garbage collector yet. Nothing survives process exit.
