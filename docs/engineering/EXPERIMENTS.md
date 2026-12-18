# Market data and performance experiments

Planned work. Start with the [five-event fixture](ROADMAP.md) and the Rust
single-writer recovery tests. Preserve a runnable file-based path throughout.

## 1. Two inputs, one replay contract

- **Mercury.** Export deterministic synthetic trade and quote events from C++20.
  Start with a file and a versioned schema. Compare event counts, source IDs,
  integer ticks and a canonical digest in Rust. Never infer quotes from fills alone.
- **Nasdaq.** Decode a documented subset of [TotalView-ITCH 5.0](https://www.nasdaqtrader.com/content/technicalsupport/specifications/dataproducts/NQTVITCHSpecification_5.0.pdf).
  Use known byte fixtures for adds, executions, cancels, deletes and replacements.
  Reconstruct displayed depth by order reference before deriving quotes. Keep
  reported trades distinct from displayed book changes. Document unsupported
  messages and stop on any that invalidate the reconstruction.
- Preserve session and transport sequence or file ordinal separately from exchange
  time and local ingest sequence. Detect gaps, duplicates and out-of-order delivery.
  Pause publication across a gap until replay repairs it. Verify against a simple
  reference book at checkpoints. A captured feed describes historical events.
  Do not rematch it as if it were Mercury's synthetic order stream.

## 2. Analytics and query correctness

After deterministic file replay, export Arrow batches to Parquet. Use DuckDB
as the independent SQL reference described in the roadmap. Keep raw revisions
available. Test missing quotes, corrections after the cutoff and equal timestamps.

- **kdb+/q.** Send bounded Rust IPC batches. Persist the consumer watermark with
  the effects or make reapplication idempotent. Disconnect after apply but before
  acknowledgement, reconnect, and compare matched quote IDs, OHLC and VWAP
  numerators and denominators against DuckDB. Record the q runtime version.
- **OCaml.** Once two consumers agree, define a typed query IR for symbol/time
  filters, projections and fixed windows. Start with an interpreter. Test predicate
  pushdown against unoptimized output, including tombstones. Use Core/Incremental
  to update window aggregates after corrections. Compare to full recomputation.
  Keep snapshot resolution ahead of any filter that could resurrect an old value.
- **External comparison.** Run one identical scan and as-of workload in ClickHouse
  or QuestDB when data is large enough. Disclose indexing and precomputation.
  Compare only queries with equivalent visibility and durability.

## 3. Ingestion and transport

After the file path has a reference digest, compare each change independently.

| Experiment | Baseline | Acceptance evidence |
| --- | --- | --- |
| Preallocated batches and bounded SPSC ring | Bounded channel, same producer and consumer | Allocation counts, queue occupancy, saturation behavior, wraparound and shutdown tests. Verify acquire/release publication and slot reuse before claiming lock freedom. |
| CPU placement and padding | Default scheduling and unpadded counters | Linux perf counters, flamegraphs, core topology and repeated pinned/unpinned trials. |
| SBE | Existing normalized file encoding | C++ and Rust golden bytes, schema compatibility and malformed frame tests. Decode ITCH before encoding normalized events. |
| Aeron IPC, then UDP multicast | Local ring, then ordinary UDP on the same hosts | Compare identical SBE payloads, loss recovery, backpressure and digest after reconnect. Separate transport receipt from durable acknowledgement. |

## 4. Storage and Linux I/O

- After crash-safe synchronous append, compare per-record sync with bounded group
  commit. Compare Linux io_uring against buffered writes with the same batch size
  and sync policy. Track partial writes, completion errors and sync ordering.
  A completed write alone cannot advance the durable watermark.
- After immutable SSTables, compare mmap with buffered reads on the same files.
  Record page faults, resident memory and cold/warm results. Hold mapped files
  alive until readers release them during compaction.
- Run YCSB-style read-heavy, update-heavy and scan mixes alongside tick replay.
  Label custom workloads explicitly. Measure write amplification, bytes read,
  backlog and recovery time as the dataset grows.

## 5. Hardware and replication

- **DPDK.** After profiling the UDP path on a supported Linux NIC, compare
  kernel networking and userspace polling at equal offered load and core budget.
  Record packet loss, CPU use and tail latency. Keep this hardware experiment
  separate from io_uring, which still uses the kernel.
- **Raft.** After deterministic single-node restart and snapshot installation,
  replicate a three-node log. Define quorum durability, committed read watermarks
  and retry identity. Kill leaders during append and snapshot transfer, partition
  a minority, heal and compare committed histories. Measure replication overhead
  separately from single-node sync. Require a separate isolation design before
  describing multi-key transactions.

## Measurement protocol

Start with 100k and 1M events. Scale replay and storage independently to 10M,
then 100M when resources allow. Exercise 1,000 seeded crash schedules, then
100,000 in a long run. Record fault coverage and preserve failing seeds.
Lost acknowledged writes under the stated failure model must be zero.

Exploratory budgets for the in-memory path only: 1M events/s, then 5–10M.
For enqueue-to-dequeue handoff, investigate p99 below 5 µs and p99.9 below
20 µs, then 1 µs and 5 µs respectively. These are hypotheses, not results or
merge requirements. Report misses and regressions.

Publish decode, handoff, durable commit, recovery and query measurements
separately. Include offered and achieved load, drops, queue depth, rejected
writes, payload size, clock, sample count, warmup, repetitions, hardware,
compiler flags, commands and raw histograms. Use scheduled arrivals for load
tests so stalls do not silently reduce offered work. Report tail percentiles
only with enough observations and show variation across runs.
