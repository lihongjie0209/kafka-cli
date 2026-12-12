# DeleteRecords high-watermark sentinel acceptance

The Rust input parser accepts offset `-1` as Kafka's high-watermark sentinel and
still rejects offsets below `-1`, negative partitions, duplicates and bad input
versions. `rdkafka::Offset::Offset(-1)` is invalid at its Rust API boundary;
the command uses `Offset::End`, which encodes the required protocol value -1.
Preview retains its protection; the original script alias still executes.

Reference: Apache Kafka source
`89ccd6a1260130e1a5ea83a0aa98a7d397482ace`,
`clients/src/main/java/org/apache/kafka/clients/admin/RecordsToDelete.java`
documents -1, and `tools/src/main/java/org/apache/kafka/tools/DeleteRecordsCommand.java`
passes the JSON offset to `RecordsToDelete.beforeOffset` without changing it.

Reproduce against a Kafka 4.3.1 distribution:

```sh
python3 tests/fixtures/verify_delete_records.py --binary NATIVE_BINARY --kafka-home KAFKA_HOME --keep
```

Or set `KAFKA_OPERATIONS_TEST_HOME` and run
`cargo test --test kafka_delete_records_integration --locked -- --ignored --nocapture`.
Python and the official JVM are test fixtures only; every native operation runs
inside the Rust binary. Temporary directories/ports and broker processes are
owned and cleaned up by the fixture.

The passing real-broker test creates five independent topics, produces three
records explicitly to partition 0, consumes their exact values and checks
earliest/latest `[0,3]` before deletion. It checks native preview leaves that
state unchanged, offset -2 fails, native execute and the compatibility alias
advance earliest to 3, and the original DeleteRecordsCommand obtains the same
result. Original GetOffsetShell independently reports each native/official
topic's earliest offset as 3; latest stays 3.

Two mixed-result cases add an existing empty partition 1 with requested offset 1.
The real broker rejects that out-of-range deletion while partition 0 succeeds.
Both implementations retain their original exit 0 behavior with the partition
error visibly reported; this change does not convert Java's permitted mixed
result exit semantics into a new global error policy. No missing-topic metadata
retry timeout is accepted as this negative fixture.

Retained evidence includes the actual broker directories, producer/consumer
outputs, native and original deletion/offset outputs, `proof.json`, binary SHA256
and `cleanup.json`. The successful run confirmed all five `[0,3] -> [3,3]`
transitions and broker cleanup. Focused parser tests, strict all-target Clippy,
format and diff checks also passed. The audit document remains a frozen pre-fix
snapshot; this acceptance record supersedes its G1 finding for this change.
