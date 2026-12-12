# Real Streams group and application recovery

## Active all-groups cross-type differential

The workload now also runs simultaneous real Rust Classic, Consumer and Share
members alongside the actual Stable Streams application. Native `all-groups`
and official `org.apache.kafka.tools.GroupsCommand` agree on all 13 queries:
unfiltered, consumer/share/streams shortcuts, each of four group types, each
actual protocol (`consumer`, `share`, `streams`), unknown protocol and a combined
type/protocol mismatch. In particular `--consumer` includes Classic+Consumer,
not Share/Streams. Type and protocol results are checked against exact group ID
sets while all four workloads remain alive; no synthetic group-name inference
is used to create membership. Consumer protocol configuration uses existing
`--command-config`, without adding product options.

Focused rerun: add `--only-all-groups` to the Python invocation below. Local
4.3.1 acceptance: `/tmp/controller-all-groups-live.log`, retained directory
`/tmp/kafka-native-operations-dq8un_mn`. `all-groups-cleanup.json` confirms all
three Rust member processes were reaped; the Streams application is stopped in
the outer finally, and `cleanup.json` records broker-exited true with no forced
cleanup. Dynamic ports are released. This adds fixture coverage only, without
claiming API89 v1 graph support or modifying the global CI/report.

This is a focused fixture/audit, not a global capability report. It uses an
actual stateful application built with the official Kafka Streams 4.3.1 library
and Kafka's original Java group tools as independent oracles. The small Java
workload is authored for this fixture; every product/admin/data command is the
Rust executable. Neither Java nor Python becomes a product runtime dependency.

```sh
KAFKA_OPERATIONS_TEST_HOME=/path/to/kafka_2.13-4.3.1 \
  cargo test --locked --features bundled --test kafka_streams_recovery_integration \
  -- --ignored --nocapture

PYTHONDONTWRITEBYTECODE=1 python3 tests/fixtures/verify_streams_recovery.py \
  --binary /path/to/kafka --kafka-home /path/to/kafka_2.13-4.3.1 --keep
```

The existing dedicated broker helper allocates dynamic loopback ports and owns
one JVM broker under a fresh temporary directory. This fixture owns its Streams
JVM and classic Rust consumer. Cleanup stops exactly those processes. `--keep`
retains evidence files, not running brokers or listeners. No auth/Share/storage
implementation or global CI/report file is changed.

## Actual application and API boundary

`NativeStreamsWorkload` sets `group.protocol=streams`, rather than creating a
classic consumer and labelling it Streams. A key-changing stream groups/counts
colors in the `color-counts` store and writes count strings to an output topic.
This creates two actual task subtopologies, a repartition topic and a persistent
changelog. The application prints its local DSL topology for workload evidence;
that is not evidence that the broker can return a full graph.

The actual 4.3.1 broker advertises StreamsGroupHeartbeat (88) v0 and
StreamsGroupDescribe (89) v0. Rust reads real Stable/Empty states, member/process
identity, `ACTIVE: 0:[0]; ACTIVE: 1:[0]` assignments and committed input offsets.
The original Java StreamsGroupCommand independently agrees on group state.

Full topology descriptions require API89 v1. The Rust `--topology` command now
rejects the v0-only broker explicitly with Unsupported containing that version
requirement; it does not silently drop the include-topology flag and treat v0
task topology as a complete node graph. The v1 codec/schema remains unit-level
coverage; this fixture makes no 4.4 broker/full-graph success claim.

## State, recovery and reset evidence

* Three input records (`red, blue, red`) produce actual red=2 output and commit
  input offset 3. Native Streams list/state/members/offsets query that live group.
* Active reset and group delete are refused without changing committed offsets.
  Active input-offset deletion is genuinely refused by the broker; native and
  Java per-partition status/errors agree and both retain their exit-zero behavior.
* Graceful stop leaves Empty with zero members. Both native and original Java
  Streams offset views contain no rows because they display active assignments;
  this behavior is preserved. Rust's generic group-offset view verifies that
  the actual retained commit is still 3. Appending two records while stopped
  gives log end 5 and lag 2.
* Removing only the application's local state directory then restarting recovers
  the count store from Kafka's real changelog: red advances to 3, not 1; the input
  commit becomes 5 and lag returns to zero. This is state restoration, not merely
  recreating a group identifier.
* When inactive, original Java offset deletion succeeds. Restoring offset 5 via
  Rust reset permits the native deletion to be tested from the same state; it
  also succeeds and actual OffsetFetch loses that input commit.
* Reset dry-run plans earliest=0 while preserving offset 5. Execute resets to 0
  and deletes both actual internal topics; a fresh metadata read confirms their
  absence. After clearing local app state and restarting, both internal topics
  are recreated. Exact output suffix `red=1, blue=1, red=2, red=3, blue=2`
  proves reset/replay rather than incrementing the old state again.
* Final inactive group deletion removes the group and both internal topics in
  fresh metadata. The user input/output topics remain. The shared classic-group
  FFI caller is separately compared against Java 4.3 in active and inactive
  states, using a real Rust consumer and restoring commits between operations.

## Shared offset-result defect

Previously `ffi::delete_group_offsets` inspected only the group-level error.
The active Streams request therefore emitted `DELETED` and `errors: []` despite
the actual partition's GroupSubscribedToTopic error. The real initial failure is
in `/tmp/controller-streams-recovery.log` and its evidence directory
`/tmp/kafka-native-operations-6orko_an`.

The FFI now returns a structured result for every partition. Both
`groups delete-offsets` and `streams-groups delete-offsets` display FAILED plus
the partition error, and preserve the original Java per-partition exit-zero
semantics. Successful rows remain DELETED. Group-level/transport error handling
is not replaced with blanket per-partition failure policy. DeleteRecords is not
modified.

## Local acceptance (2026-12-12, Linux glibc)

The final focused fixture exited zero with all assertions above:
`/tmp/controller-streams-recovery-final.log`. Retained evidence directory:
`/tmp/kafka-native-operations-a_3z84p4`, including original/native active/inactive
offset-deletion logs, state/lag/output logs, metadata absence/recreation checks
and `cleanup.json` confirming broker exit without forced cleanup.

386 all-feature library tests passed (`/tmp/controller-streams-unit.log`). Strict
all-target/all-feature clippy passed (`/tmp/controller-streams-final-clippy.log`),
and the opt-in wrapper compiled (`/tmp/controller-streams-wrapper.log`). Java
compilation, Python syntax, rustfmt and diff whitespace checks passed.
This does not claim classic `streams-application-reset` full-strategy/force
coverage, Streams v1 full graphs, or a repeated global integration matrix.
