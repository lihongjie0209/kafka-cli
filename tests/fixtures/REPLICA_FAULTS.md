# Replica verification fault acceptance

Runtime verification is entirely in the Rust binary. The Python frame proxy is
an opt-in test fixture; official Kafka Java processes are brokers and an oracle.
No broker response is fabricated from a unit-test encoder.

## Reproduce

```sh
python3 tests/fixtures/verify_replica_faults.py --kafka-home KAFKA_4_3_1 --binary NATIVE_BINARY --keep
```

Or set `KAFKA_REPLICA_TEST_HOME` and run
`cargo test --test kafka_replica_faults_integration --locked -- --ignored --nocapture`.
All ports and directories are allocated per execution. Failures retain evidence;
every exit path terminates verifier/broker processes and closes proxy listeners.
`--keep` also retains successful evidence. No global Kafka service is modified.

## CI progress-timeout diagnostics (2026-12-12)

CI ca52f71 reached the native healthy/offset/CRC checks and the separate topic
selection case, but its original CRC oracle did not meet the existing 45-second
progress predicate. The old failure output did not include that oracle's log or
threads, so its cause is unproven. Each invocation explicitly has its own
temporary `log.dirs`; there is no shared default broker directory. Default Rust
test concurrency runs two complete RF=2 fixtures (four broker JVMs plus oracles).
Using `--test-threads=1` isolates their resource demand while retaining both
cases and every assertion; it is not proof that CPU contention caused the failure.

On a failed deadline, `failure-<case>.json` now records PID/exit states, each
broker's endpoint/log directory, API/version request counts, Fetch-response
counts, injection state, active connections, proxy errors and at most 4096 bytes
per log tail. A live original oracle also gets a `Thread.print` capture named
`failure-<case>-<pid>-threads.txt` when jcmd is available. That diagnostic has its
own eight-second bound **after failure**; it does not extend or retry the original
45-second progress predicate, swallow failure, or relax checksum/offset/cleanup
assertions. The original offset-only shutdown fallback remains unchanged.

Local Rust 1.96 bundled-test entrypoint comparisons passed both ignored cases:
JDK17 serial (`/tmp/controller-replica-jdk17-serial.log`, 112.57s), JDK17 default
parallel (`/tmp/controller-replica-jdk17-parallel.log`, 54.43s), and an initial
JDK21 parallel baseline (`/tmp/controller-replica-ci-repro.log`, 111.03s). All
retain the original CRC diagnostic, offset-4/lag-zero progress and exit checks.
The old CI timeout was not reproduced. Actual live-JDK17 jcmd snapshot smoke and
owned-process cleanup are recorded in `/tmp/controller-replica-diagnostic-smoke.log`;
that smoke validates diagnostics, not a reproduction of the CRC timeout.

## Real data and injection boundary

Two real Kafka 4.3.1 brokers host a partition assigned to `[1,2]` with ISR `[1,2]`
and `min.insync.replicas=2`. Four separate native synchronous produces use
`acks=all` and no compression; a native consumer reads their actual values.
The fixture checks that both physical partition logs contain the same bytes.

Broker replication uses a separate INTERNAL listener. Only EXTERNAL client
Fetch responses pass through the proxies. A proxy captures original bytes from
each broker and proves they occur in the broker's real log before changing the
offset-zero batch for broker 2, including retries until the verifier advances.
This models persistent divergence rather than relying on a single startup
response being compared. The logs must remain unchanged after every fault.
The parser handles native Fetch v12 and the original tool's Fetch v18, including
flexible arrays, topic IDs, aborted transactions and tagged fields.

| Fault | Mutation of one real batch | Native result |
|---|---|---|
| healthy | none | no mismatch; advances to offset 4, lag 0; SIGINT exits 0 |
| offset | first batch base offset 0 → 1, outside its CRC region | original diagnostic, exit 1 |
| checksum | change one payload byte and recompute a valid CRC32C | original checksum diagnostic; still reaches offset 4 / lag 0; SIGINT exits 0 |
| overflow | base offset = i64::MAX | explicit next-offset overflow error, exit 2, no panic |
| magic | magic = 9 | unsupported batch error, exit 1, no panic |
| length | batch length = -1 | invalid batch length error, exit 2, no panic |

The offset mismatch now propagates as an invalid-data Result, preserving CLI
exit 1 while allowing fetch futures/client state to unwind. Error exits and
SIGINT both print `Stopping all fetchers`. Checksum mismatches intentionally
remain nonfatal, matching the original tool rather than becoming CRC validation
errors for a single replica. Arithmetic is checked before advancing offsets.

## Official-tool differential and observed JVM limitation

Both implementations receive the same independently injected offset and checksum
faults from actual broker responses. Their diagnostics identify the same offset
and checksum pair. In the checksum case, both remain alive, advance to offset 4
and report zero lag before the fixture sends SIGINT.

In the observed Kafka 4.3.1 / Java 21 offset case, the original tool prints the
correct mismatch but can hang during `System.exit`: its shutdown hook waits in
`ShutdownableThread.awaitShutdown` for the fetcher executing `Exit.exit`.
The fixture records a thread dump when `jcmd` is available, then bounds this
**oracle-only** cleanup with SIGKILL. Its exit JSON explicitly records
`forced_oracle_cleanup=true` and exit -9; this is not reported as a graceful
original exit 1. The native verifier must exit 1 itself and may never use this
fallback. Original checksum SIGINT completed with exit 130; native SIGINT exited 0.

## Evidence from the real-broker execution

The retained execution with persistent fault injection used native SHA-256
`5a9ce3df3fed119af6e2abd34766c93f1086be594b35883d8e574ae15c38d014`.
Both 356-byte physical topic logs had SHA-256
`a255bd990f476348c8b48131a2b8d5601ee299f3c3d8d45af0c790bc540d901d`.
Both tools diagnosed original checksum `3628369818` versus injected checksum
`3318505764` at offset 0, then reached offset 4. Every case had zero remaining
proxy connections; all brokers/verifiers exited and all proxy listeners closed.

Each retained evidence directory contains:

- `real-rf2-metadata.json`, four produce outputs and `real-consumed-values.txt`;
- actual broker partition logs and `disk-before.json` / `disk-after.json`;
- per-case native/original diagnostics and exit/cleanup JSON;
- `proxy-evidence.json` with original/mutated batch bytes, CRCs, broker IDs,
  Fetch versions, response counts and proxy parser errors;
- optional original offset JVM thread dump and final `cleanup.json`.

Additional Rust unit tests cover Result propagation, nonfatal checksum progress
and offset arithmetic boundaries. They supplement the real-broker/frame-proxy
integration; they are not its acceptance evidence.
