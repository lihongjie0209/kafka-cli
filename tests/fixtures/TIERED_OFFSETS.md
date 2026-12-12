# Real tiered-storage offset acceptance

Run the test-only broker workload with a genuine Kafka 4.3.1 distribution:

```sh
KAFKA_OPERATIONS_TEST_HOME=/path/to/kafka_2.13-4.3.1 \
  cargo test --locked --features bundled --test kafka_tiered_offsets_integration -- --ignored --nocapture
```

`FixtureRemoteStorage.java` is a test-only filesystem RemoteStorageManager. It
copies actual broker segments and indexes; the broker uses Kafka's real
TopicBasedRemoteLogMetadataManager. Neither this plugin nor the Java/Python
fixture is loaded or executed by the Rust CLI at runtime.

The fixture produces 160 records, waits for remote upload and local eviction,
asserts that the first local `.log` no longer exists, and consumes record zero
through the native CLI. This proves an actual remote read, not just enabled
configuration or a mocked ListOffsets response.

The final local run matched official GetOffsetShell for six queries:

| Query | Actual offset |
|---|---:|
| earliest | 0 |
| latest | 160 |
| earliest-local | 126 |
| latest-tiered | 125 |
| earliest-pending-upload | 126 |
| max-timestamp | 159 |

Actual uploaded inclusive ranges were `[0,62]` and `[63,125]`. These exact
boundaries are an observation, not a portable batching contract; assertions
compare native and official results and require local eviction/remote data.

Evidence: `kafka-native-operations-iq5h_yys`, log
`kafka-tiered-offsets-final.log`; cleanup reported passed=true,
broker_exited=true, forced_cleanup=false. Earlier setup attempts with a segment
size below Kafka's minimum failed and are not passing evidence.

Scope: one real Kafka 4.3.1 broker and a local filesystem remote-store plugin.
This does not validate cloud-specific plugins, all Kafka versions, remote-store
authentication, remote failures, or multi-broker tiered reassignment.
