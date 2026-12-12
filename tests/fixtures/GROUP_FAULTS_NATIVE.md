# Finite native group failure acceptance (N14)

This independent audit covers only the four approved Kafka 4.4 scenarios, in
order: A mixed group authorization; B mixed topic offset authorization;
C actual coordinator failure; D KIP-848 two-member rebalance/epoch convergence.
It is not a global completion report or a version/role Cartesian matrix.

## A/B: actual authorization outcomes and side effects

`verify_group_faults.py` starts one dedicated dynamic-port combined Kafka 4.4
JVM, with one restricted SASL/PLAIN principal. The internal administrator is
used only to create test resources, seed actual consumer commits, grant ACLs,
and independently read final state. Java is the official test oracle only.
Native and Java use separate valid configuration files with the same principal,
endpoint and ACLs. Credential text must never appear in captured output.

Real acceptance passed at `/tmp/kafka-native-operations-sz6ftxo8`, log
`/tmp/controller-group-auth-probe.log`. The binary was the frozen debug/bundled
`/tmp/kafka-native-jmx-dgc-algorithms-bin`, SHA256
`f2d55dd34f6286f49c11a8e15abdab7d57fe62962840f1e5307333cd1ad743d4`.
No group product change was necessary.

| Action | Original exit | Native exit | Real result |
| --- | --- | --- | --- |
| mixed describe state | 0 | 2 | Both report genuine GroupAuthorization; original does not retain the allowed group's row in this observed case |
| mixed group delete | 0 | 1 | Allowed group deleted; denied group preserved with exact committed offset 5; native per-group DELETED/FAILED rows retained |
| mixed topic offset delete | 0 | 0 | Allowed topic offset removed; denied topic remains exactly 5; native per-partition FAILED/error plus DELETED/success and envelope error retained |

Preview leaves both target groups/topic offsets unchanged. The native delete
commands are compared against the exact original side effects, with state
restored before the native mutation. No blanket exit policy is imposed on the
original or on partition-level failures. Group-level success cannot hide a
partition rejection or label that partition DELETED. `results.json` records
each observed process exit; `cleanup.json` reports passed, broker exited and
no forced cleanup. Only this fixture's resources are stopped.

An earlier invalid fixture used Java JAAS properties as native librdkafka
configuration. Its credential guard stopped immediately and its owned broker
was reaped. This is not A/B passing evidence. That diagnostic issue was sent to
the auth owner; its private evidence directory remains mode 700 and its raw
value is not copied into this audit. The current fixture uses valid separate
configurations, not a substituted identity or reduced permission test.

## C: actual coordinator loss, typed retries and one budget

`verify_group_coordinator.py` owns three combined nodes, an offsets topic with
RF=3/ISR=3, and SASL forwarding gates. The gates record only API keys, never
request bodies/authentication values. After the actual old coordinator receives
an OffsetDelete frame, the gate holds it without forwarding, kills precisely
that owned coordinator process, and closes the connection. The fixture launches
one CLI mutation, with one 15-second outer deadline and no shell mutation retry.
The old process is then restarted from its existing data directory.

The original failure is retained at `/tmp/kafka-native-operations-f0t9ysqh`:
the command returned transport error/exit 2 after 324 ms. That failed iteration
needed one additional owned process force-reaped during cleanup after quorum
loss; its existing cleanup record is not rewritten or claimed as clean.

The minimal runtime fix is `094ef50aa5dcbf7b19ec0f1e5dcb95152f2ec05a`, only
`src/ffi.rs`. It preserves typed top-level errors and retries only TRANSPORT,
NOT_COORDINATOR, COORDINATOR_NOT_AVAILABLE and LOAD_IN_PROGRESS. Every attempt
uses the original remaining budget. Success, authorization and per-partition
partial results are not replayed. Budget exhaustion returns an explicit failure.
No shared poll helper, commands, auth, vendor or server default is changed.

The first fixed run passed at `/tmp/kafka-native-operations-_5an19xp`, but took
14,820 ms of 15,000 ms. To give the CI fixture useful margin, only its dedicated
three-node broker heartbeat/session settings are 500/3000 ms. Its shutdown
disables controlled shutdown and concurrently terminates owned processes. The
same final configuration was then used for both binaries:

| Artifact | Evidence | Actual result |
| --- | --- | --- |
| baseline | `/tmp/kafka-native-operations-rq_hjlft` | transport error/exit 2 after 556 ms; all owned processes reaped, no cleanup force |
| fixed | `/tmp/kafka-native-operations-kuln8sjw` | exit 0 after 4,857 ms; coordinator 1→2, actual offset deletion, ISR3 restoration and durable deletion after old node restart |
| final fixed plus exhaustion tail | `/tmp/kafka-native-operations-46g3xm43` | exit 0 after 5,605 ms; coordinator 2→3, exact deletion and recovered-state readback |

The final tail restores the known offset 5, then fails every OffsetDelete frame
before forwarding. Twenty-one actual attempts exhaust one 1500 ms FFI budget
with exit 2 and `group offset deletion deadline exhausted`. CLI wall time,
including metadata and teardown, was 1638 ms under a separate 4000 ms outer
safety bound. Administrator readback remains exactly 5. This is evidence of
zero mutation **only for this unforwarded gate case**. A normal network timeout
after forwarding can leave a mutation outcome unknown; no general zero-side-
effect, atomicity or exactly-once claim is made.

Final C cleanup records one intentional fault SIGKILL, then normal TERM of the
two surviving and restarted processes, with every PID reaped and no cleanup
force. The fixed debug/bundled binary is frozen at
`/tmp/kafka-native-group-faults-fixed-bin`, SHA256
`1483eb6230c52399004e0af600e45f17d847f8f67459f7f517bae70c3d21d1e2`.
Logs are `/tmp/controller-group-coordinator-final-baseline.log`,
`/tmp/controller-group-coordinator-final-live.log` and
`/tmp/controller-group-coordinator-budget-final.log`.

Because OffsetDelete's common FFI path changed, only B's affected offsets case
was rerun at `/tmp/kafka-native-operations-jrgwm1yc`, log
`/tmp/controller-group-offsets-fix-regression.log`. It passed with original/native
exit 0, real denied-partition FAILED/error and successful-partition DELETED,
exact readback, no credential output and no forced cleanup. The unaffected A
matrix was not repeated.

## D: real KIP-848 membership, epochs and commits

`verify_group_epochs.py` owns one Kafka 4.4 node and two native consumers using
`group.protocol=consumer`, the same one restricted principal and four actual
topic partitions. It passed at `/tmp/kafka-native-operations-jnmiqsi5`, log
`/tmp/controller-group-epochs-probe.log`:

- Real 1→2→1 stable membership has group/target epochs 2→3→4. Every member's
  current epoch converges to the target; current/target assignment agree.
- Every stable assignment snapshot covers all four partitions without overlap.
  Both members actually deliver post-rebalance records. Rebalance redelivery
  is allowed; no exactly-once claim is made.
- The actual official Java ConsumerGroupCommand agrees on group/target epoch,
  member IDs and each member's current/target epoch at each stable stage.
- All 68 unique, partition-addressed physical records are read. Final committed
  offsets are 17 on all four partitions, lag zero. Each record's actual topic,
  partition, offset and payload are checked.
- Both native consumers exit zero after SIGINT; final group state is empty.
  Broker TERM returns 143, every process is reaped and no forced cleanup occurs.

That pre-C-fix binary's recorded SHA256 is
`7571e4beae750f34163098bad8bec30b67e4f1c2bdd745b064c313b94b099158`.
C changes only offset deletion, which D does not invoke. Later helper fault
switches default off; the shortened broker session and disabled controlled
shutdown apply only to C's three-node fixture. They do not change D's behavior.
No D version/role matrix is inferred from this single real Kafka 4.4 acceptance.

The existing independent `tests/kafka_group_faults_integration.rs` has separate
ignored A/B, C and D cases; run it with `--ignored --test-threads=1`. CI wiring
and the global completion status remain owned by the parent agent.

## Focused validation and boundaries

The expanded policy unit actually passed: all four approved typed transient
codes return true; success and group/topic/cluster/SASL authorization failures
return false. Log `/tmp/controller-group-faults-final-unit.log`. The final
bundled `clippy --lib --tests -- -D warnings` passed, including `cfg(test)` and
all integration targets (`/tmp/controller-group-faults-final-alltests-clippy.log`).
Rust 1.88 library check passed (`/tmp/controller-group-faults-check188.log`);
network binaries were built with Rust 1.96, debug/bundled. Formatting, Python
syntax and diff checks passed. No musl, release build or publication occurred.

Final predicates require an actual nonempty offsets partition/RF/ISR row and
an actual Empty group row, avoiding vacuous empty-container success. Retained
real evidence has exactly one offsets partition row both before failure and
after recovery, and a real Consumer/Empty/members=0 final D state. The approved
A–D scope is covered; this does not declare the wider project's completion or
an exhaustive coordinator, endpoint, authorization or version matrix.
