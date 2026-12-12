# Real Share group offset administration

This focused fixture uses a dedicated Kafka 4.3.1 broker, actual Rust Share
consumption/acknowledgements, native offset reads and the original Java
`org.apache.kafka.tools.consumer.group.ShareGroupCommand` as an independent
admin oracle. Java/Python remain test dependencies; product runtime is Rust.

```sh
PYTHONDONTWRITEBYTECODE=1 python3 tests/fixtures/verify_share_group_offsets.py \
  --binary /path/to/kafka --kafka-home /path/to/kafka_2.13-4.3.1 --keep

KAFKA_OPERATIONS_TEST_HOME=/path/to/kafka_2.13-4.3.1 \
  cargo test --locked --features bundled --test kafka_share_offsets_integration \
  -- --ignored --nocapture
```

The existing helper assigns dynamic ports, owns one broker JVM and records
cleanup. The fixture owns/reaps its consumer. Coordinator warmup follows the
existing Share fixture: lazy coordinator-topic initialization is completed
before measuring consumption. `--keep` preserves logs, never processes.
`--only-boundaries` skips the successful strategy pairs for focused follow-up.

## Actual version and state boundaries

The local original 4.3.1 tool's help is recorded at
`/tmp/controller-share-original-help.log`: supported reset targets are
`--to-earliest`, `--to-latest`, `--to-datetime`, with `--topic`/`--all-topics` scope.
Unlike the newer fixed source snapshot, that actual executable does not accept
`--to-offset`, `--to-current`, or `--from-file`. This fixture uses only the actual
original's options, including datetime for resetting the seed position. It adds
no product options and does not label newer-source CLI behavior as 4.3.1 oracle
coverage. Existing native additional targets are outside this differential.

Share `start_offset` is the lower bound for in-flight records, **not** a classic
consumer's next committed offset. Some later records may already have completed
delivery (see Kafka's `SharePartitionOffsetInfo` Javadoc). Acknowledgement evidence
therefore combines actual record values with Share lag and later delivery tests;
it does not falsely require the start offset to equal log end after consumption.
For admin resets, the start-offset readback is checked against the requested
actual timestamp/earliest/latest result.

## Checks

* Eight real timestamped records, DeleteRecords low watermark 2, and real
  delivery of offsets 2..7 to a live Rust Share member. DeleteRecords setup
  checks envelope and per-row errors, retaining its compatible exit policy.
* Native and original active-group reset dry-run/execute and offset deletion
  are refused. Actual offsets and complete topic sets remain unchanged; error
  output is inspected rather than assuming original topic errors imply exit 1.
* From identical inactive seed start offset 5, native/original earliest -> 2,
  latest -> 8, datetime -> 4, and all-topics earliest -> 2. Every dry-run preserves
  offsets/topics; every execute has an exact independent offset readback and
  preserves topics.
* Invalid datetime, nonexistent partition and nonnumeric partition selector
  are refused without offset/topic mutations. The original catches some such
  execution exceptions, prints Error and exits zero; assertions inspect errors
  and actual state, without imposing a blanket exit policy on the product.
* Reset earliest changes real subsequent delivery: offsets 2..7 are replayed.
  Reset latest yields no old records. Inactive native offset-delete preview
  preserves state, and native/original execute remove the actual topic offset
  state, checked by a fresh describe rather than a status string alone.
  A separate consumer without reset first proves acknowledged records are not
  redelivered, strengthening the delivery/ack evidence beyond lag alone.

This is a single-broker 4.3.1 fixture, not a claim of all service versions,
authorization combinations, coordinator failover or multi-topic partial-error
coverage. Group deletion and mixed-group operations are separate remaining
acceptance work. No auth/storage/perf/date/CLI/global CI report is modified.

## Local acceptance (Linux glibc, 2026-12-12)

All four native/original strategy pairs passed with exact readbacks in
`/tmp/controller-share-group-offsets-final.log`, retained directory
`/tmp/kafka-native-operations-b6wtyrz9`. That development iteration stopped on
an overly strict fixture expectation that original invalid-datetime must exit
nonzero; it is not a product defect or a full-fixture success claim.

Corrected negative/error semantics, actual acknowledged-record no-redelivery,
earliest replay, latest no-replay and native/original offset deletion all passed
in `/tmp/controller-share-group-offsets-boundaries-final.log`, directory
`/tmp/kafka-native-operations-_17qsjm4`. It ran with `--only-boundaries` to avoid
repeating the successful strategy matrix. Its `cleanup.json` reports
`passed: true`, `broker_exited: true`, `forced_cleanup: false`;
`share-consumer-cleanup.json` confirms the owned consumer was reaped.

Strict all-target/all-feature clippy passed in
`/tmp/controller-group-residual-clippy.log`; rustfmt, Python syntax and diff
checks passed. No product defect was exposed by the completed 4.3.1 cases, so
this change is fixture/audit only. Newer-version targets remain explicitly
outside these success claims.
