# Real unclean election and acknowledged data-loss boundary

`bash scripts/test-multi-broker.sh /absolute/path/to/kafka` runs the original
three-broker recovery/migration/throttle/preferred-election/replica checks and
the new dedicated unclean scenario. Set `KAFKA_TEST_UNCLEAN_ONLY=1` to isolate
it, and `KAFKA_TEST_KEEP_EVIDENCE=1` to preserve JSON readback. Failures always
retain evidence. Only the uniquely named Compose project is removed.

The topic is RF2 `[1,2]`, with automatic unclean election disabled. The first
record is acknowledged with `acks=all`. Broker2 is stopped and must leave ISR;
the second record is acknowledged only by broker1. The fixture reads LEO=2,
stops broker1, then restarts the stale broker2. Controller3 remains alive and
broker2 restores a controller quorum majority; discovery must report broker2
unfenced and the partition leader must still be -1 before explicit election.

The native command then elects broker2 with `unclean`, and readback requires
leader2 / ISR `[2]` / LEO=1. This is an actual data-loss demonstration in a
disposable fixture, not a no-op preferred-election request. Do not use this
scenario on existing/user clusters.

The test exposed and fixed a real FFI defect: librdkafka can return a non-null
error object with code `NO_ERROR`. Pointer-only classification incorrectly
reported `error: "Success"` and failed after the broker had performed election.
The fix classifies the code, preserving genuine errors and ElectionNotNeeded
as a distinct successful no-op. Focused election tests (10) and the full
three-broker script passed after the fix.

Final exact readback: `kafka-final-unclean-exact.log`, retained evidence
`tmp.u5PRB3ZZtY`; full regression: `kafka-final-unclean-full.log` and
`tmp.0Cj5u69VHa`. The exact run reads offsets 2 then 1 and verifies leader/ISR.
Binary SHA256: `32e3e400070516f77eb66ed3d7078b216e06ba9ede9aec076cf338109e75e78a`.
All fixture containers/network were removed and ports 19092/29092/39092 were
confirmed unbound. Earlier setup failures and pre-fix false-error results are
not counted as passing runs. Scope is Kafka4.3.1, plaintext, RF2 under one
specific failure order; this does not prove every election/security combination.

The same script verifies that `api-versions --broker 1` returns that broker's
actual APIs and an explicit missing broker999 is rejected rather than returning
an empty successful selection. This selector is a native extension contract.
