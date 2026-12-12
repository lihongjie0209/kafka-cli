# Explicit topic partition-limit guard and wire baseline

This first, independently reviewable change rejects an explicit
`--partition-size-limit-per-response` instead of silently ignoring it in the
native describe path. It returns Unsupported before connecting. Ordinary
describe remains the existing librdkafka path, and positive integer parsing is
unchanged. This is a temporary guard, **not** delivery of native pagination.
The follow-up implementation must replace the guard with actual public API75
requests, limit propagation and complete cursor traversal.

The vendored librdkafka 2.12.1 public C header/bindings expose DescribeTopics but
no response partition-limit setter. This is a limitation of that interface,
not a Kafka/Rust impossibility. The public DescribeTopicPartitions v0 codec is
already available in the Rust protocol dependency; no JVM runtime is needed to
implement the follow-up.

```sh
python3 tests/fixtures/verify_topic_partition_limit.py --binary NATIVE_BINARY --kafka-home KAFKA_4_3_1 --keep
cargo test --test topic_partition_limit --locked
```

The real Kafka 4.3.1 fixture creates a three-partition topic. The native explicit
limit fails clearly and a frame proxy sees no connection/request from that
invocation. Default native describe returns partitions 0,1,2. The original
TopicCommand with limit 1 actually sends API75 v0 requests with
ResponsePartitionLimit=1 and cursors null, partition 1, partition 2, then returns
all three partitions. This proves a real public-wire pagination baseline rather
than inferring support from a schema or CLI option alone.

Raw original requests, cursor/limit observations, both outputs, broker data,
binary fingerprint and cleanup proof are retained by `--keep`. The ordinary
native guard test targets a disconnected endpoint with a long client timeout
and requires the immediate capability error, proving it does not just time out.
Python/proxy and original Java are test-only; no runtime helper is introduced.
