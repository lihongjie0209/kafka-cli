# Real transaction recovery acceptance

This fixture closes the abort/find-hanging/forceTerminateTransaction evidence
gap without adding runtime dependencies or changing global CI/reporting.

```sh
cargo test --locked --features bundled \
  --test kafka_transactions_recovery_integration -- --ignored --nocapture
# Or use an already built Rust binary:
python3 tests/fixtures/verify_transactions_recovery.py --binary /path/to/kafka
```

Docker `apache/kafka:4.3.1` and Python are test infrastructure. All producers,
consumers and recovery mutations use the Rust CLI. Kafka's original Java
`kafka-transactions.sh` runs inside the test image only as an independent oracle.
No product implementation launches Java or Python.

## Actual records and effects

Each scenario creates its own topic. `producer-perf-test` uses a transactional ID,
one-hour transaction duration/timeout and a low throughput, keeping real batches
open. A committed `before` record precedes the transaction; a nontransactional
`after` record is appended behind it. Initially read_committed returns only
`before`, while read_uncommitted contains the transactional payload.

* **abort by start offset:** DescribeProducers identifies the real start offset.
  An invalid offset is rejected without clearing the open state. The correct
  marker advances read_committed to `before, after`, hiding all aborted payloads.
  read_uncommitted still contains those payloads. Java independently confirms the
  coordinator originally owned the open transaction.
* **forceTerminateTransaction:** the original Rust CLI producer is still running
  when termination is requested. It actually exits nonzero and reports fencing.
  The producer epoch/identity advances and its state becomes Empty/CompleteAbort; Java
  agrees it is no longer Ongoing. read_committed advances without exposing the
  aborted original payload. This is not a missing-ID or capability-only test.
* **real orphan:** a coordinator-owned open transaction first produces no hanging
  result. The test then quarantines only this disposable broker's coordinator
  log directory and crashes/restarts it. Its data topic's open batch survives,
  but the coordinator has lost ownership. Rust and Java find-hanging identify the
  same producer ID and start offset. Rust abort with explicit producer ID/epoch/
  coordinator epoch clears it; read_committed advances, aborted payloads remain
  hidden, and find-hanging returns no rows.

## Fault and cleanup boundary

Every port is dynamic. The container name is unique to the fixture PID. Broker
data is entirely in that container's writable layer; the sole host fixture mount
is read-only. To create an orphan, the fixture moves exactly
`/tmp/kafka-data/__transaction_state-0` to `/tmp/quarantined-transaction-state`
inside its own container, then sends KILL and starts that same container. Data
topic files and `__cluster_metadata-0` are not modified. Final cleanup kills only
the fixture's producers, removes that exact container and closes its test proxy.
No other workspace container or host broker data is touched.

Kafka rejects public DeleteRecords on the internal transaction-state topic. The
fixture explicitly checks the JSON row error and confirms ownership is intact;
it does not infer setup success from exit zero. The original tool's per-partition
exit-zero compatibility behavior is preserved, consistent with G1's
`DELETE_RECORDS_SENTINEL.md` evidence. No DeleteRecords behavior change is part
of this work.

## Reproduced product bug and fix

The test TCP proxy never fabricates an API response. On an otherwise healthy
coordinator-owned transaction it closes requests for ListTransactions (66), then
DescribeTransactions (65), one at a time. The old SDK aggregate can discard
transport/decode failures and return an empty result. Before the fix, this was
misreported as a successful hanging transaction with `errors: []`.

Find-hanging now reuses the checked per-broker ListTransactions path with its
producer-ID filter. Missing DescribeTransactions results and errors fail before
writing rows. The genuine TransactionalIdNotFound race remains an allowed
no-owner result, matching original Kafka TransactionsCommand behavior; other
errors do not establish an orphan. Each injected TCP failure now returns nonzero
with no hanging output; restoring RPCs again yields the owned/non-hanging state.
When no open candidates exist, no coordinator query is required: the fixture
also drops API66 after recovery and confirms an empty successful result without
any API66 attempt, matching the original tool's empty-candidate behavior.

## Local evidence (2026-12-12, Linux glibc)

* `/tmp/controller-transactions-baseline-fault.log`: old binary really returns
  exit zero and a false `txn-hanging` row when API66 is disconnected.
* `/tmp/controller-transactions-recovery-final2.log`: exit zero for all actual
  abort, fencing, API66/API65 refusal and orphan-recovery assertions above.
* `/tmp/controller-transactions-unit.log`: 378 all-feature library tests passed.
* `/tmp/controller-transactions-clippy-final.log`: strict all-target/all-feature clippy
  passed. `cargo fmt`, `git diff --check` and Python syntax checks passed.

The fixture's container, dynamic ports, proxy and producer processes were all
released. No musl or broad integration matrix was repeated for this change.
