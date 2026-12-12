# Classic application reset: real commits and original-tool differential

This focused fixture fills the classic `streams-application-reset` strategy and
force gaps left by the separate Streams-protocol application recovery fixture.
It uses a real Rust classic consumer to create group membership and commits,
and the official Kafka 4.3.1 `StreamsResetter` as an independent admin oracle.
Python and Java are test dependencies only; product commands remain Rust.

```sh
PYTHONDONTWRITEBYTECODE=1 python3 tests/fixtures/verify_classic_streams_reset.py \
  --binary /path/to/kafka --kafka-home /path/to/kafka_2.13-4.3.1 --keep

KAFKA_OPERATIONS_TEST_HOME=/path/to/kafka_2.13-4.3.1 \
  cargo test --locked --features bundled --test kafka_classic_streams_reset_integration \
  -- --ignored --nocapture
```

`--only-boundaries` skips the strategy matrix when checking a scope-only fix.
`--only-force` further limits validation to the real member lifecycle.
The helper allocates dynamic loopback ports and owns exactly one dedicated
broker JVM. The fixture owns its Rust consumers, reaps even paused consumers,
and records broker cleanup. `--keep` retains evidence, not processes/listeners.

## State assertions

The input has ten timestamped records and a real DeleteRecords low watermark
of 2. Setup checks both JSON envelope and per-row errors before proceeding.
The initial Rust consumer actually commits input=10, extra input=4 and
intermediate=3. Each strategy starts again from commits 5/2/1.

* Default/earliest -> 2; latest -> 10; exact -> 4; low/high exact values clamp
  to 2/10. Shift +3/-2 -> 8/3; extreme shifts clamp to 2/10.
* Datetime selects offset 7 from actual record timestamps. P5D selects 5 and
  PT0S selects 10. CSV selects input=7/extra=3; high CSV values clamp to 10/4.
* Every native and Java strategy dry-run compares the entire retained commit
  map and topic set before/after. Execute checks actual OffsetFetch results,
  intermediate seek-to-end=3, and fresh metadata confirming deletion.
* Explicit input/intermediate names deliberately end in `-changelog` and
  `-repartition`; they remain user topics. Only the selected application
  internal topic is deleted. Another inferred internal topic, user output and
  a foreign application's topic all remain.
* Malformed, nonnumeric, empty, missing-input and out-of-scope CSV plans fail
  before any offset write or topic deletion. Out-of-scope includes another
  topic, a nonexistent partition of the selected input, and an intermediate
  topic row. Invalid internal-topic allowlists preserve all commits and topics
  in native. Java checks that allowlist after committing offsets: the fixture
  explicitly checks its partial offset changes and unchanged topics rather
  than claiming the original has the same atomicity. Existing native duplicate-key/negative-offset rejection is
  checked separately: Java's parser uses last-wins/clamping semantics, so the
  fixture does not falsely claim those two cases are identical.
* A live member is refused without force. For force, SIGSTOP leaves a real
  committed member with a 60-second session timeout. Both tools actually
  evict it. Force execute resets offsets/deletes the allowed internal topic.
  **Force plus dry-run also evicts members first**, following the original
  tool; only offsets/topics are asserted unchanged. Invalid plans do not
  promise unchanged membership when force was requested.

## Defect and baseline evidence

Before the fix, native CSV planning checked required rows but silently ignored
extra rows. A CSV with a valid input row and a foreign topic row returned
UPDATED/DELETED, committed input=7/intermediate=3 and deleted the allowed
internal topic. The original tool rejected the same CSV before committing or
deleting (its `checkOffsetRange` raises an error for an unselected partition).
The native fix validates **every** CSV key against selected input partitions
before mutations; missing rows are still validated while building the complete
plan. The original force-before-validation membership order is preserved.

Baseline: `/tmp/controller-classic-reset-baseline.log`, retained directory
`/tmp/kafka-native-operations-zn6kgndp`. All 15 native/Java strategy pairs passed;
the additional out-of-scope CSV assertion exposed the real mutation defect.
`outside-scope-True.log` records the original-tool rejection and unchanged state;
`outside-scope-False.log` records native's erroneous success. `cleanup.json`
confirms the owned broker exited without forced cleanup despite test failure.

## Follow-up acceptance

`/tmp/controller-classic-reset-fixed.log` and evidence directory
`/tmp/kafka-native-operations-k7_108tq` demonstrate the fixed CSV negatives.
That iteration stopped at an overstrict Java internal-allowlist assertion:
the original commits first, unlike native's safer early refusal. The corrected
differential passed in `/tmp/controller-classic-reset-final.log`, directory
`/tmp/kafka-native-operations-yqswcr3w`.

The latter iteration's second force case paused a newly appeared member before
assignment, because previous commits were already at log end. Its UnknownMember
result is a **fixture readiness failure**, not product success/failure evidence.
The fixture now requires all three actual assigned partitions before SIGSTOP.
The corrected four-case force run passed in
`/tmp/controller-classic-reset-force.log`, directory
`/tmp/kafka-native-operations-6z9ioih8`: native/Java dry-run evicted members while
preserving offsets/topics, and native/Java execute reset/deleted as requested.
Its cleanup reports `passed: true`, `broker_exited: true`,
`forced_cleanup: false`.

Final force evidence with distinct native/Java dry-run/execute log names and
complete post-execute offset/topic assertions:
`/tmp/controller-classic-reset-force-final.log`, directory
`/tmp/kafka-native-operations-tju6ac17`. All four cases passed and cleanup again
reports passed/broker-exited true and forced-cleanup false. Dynamic broker
37917/controller 38271 listeners were released. Consumer logs show three
assigned partitions before each pause, member readback is empty after eviction,
execute commits are exactly input=2/extra=4/intermediate=3, and only the allowed
internal topic disappears.

Four relevant all-feature unit/CLI tests passed in
`/tmp/controller-classic-reset-unit.log`. Strict all-feature/all-target clippy
passed in `/tmp/controller-classic-reset-clippy.log` (the existing dependency
lifetime warning is retained); rustfmt, Python syntax and diff checks passed.
No full matrix, JVM product runtime or global CI/report change is introduced.
