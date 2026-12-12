# Native Java-pattern discovery and performance locale routing

Run against an official Kafka distribution/JDK (test-only dependencies):

```sh
KAFKA_OPERATIONS_TEST_HOME=/path/to/kafka_2.13-4.4.0 \
  cargo test --locked --features bundled --test kafka_native_regex_locale_integration \
  -- --ignored --nocapture
```

The fixture creates one isolated dynamic-port broker and uses the Rust CLI to
produce physical records and consume them. The Java-only topic pattern combines
lookahead and a backreference, with full matching:
`(?=native-regex-(?:aa|bb)$)native-regex-([ab])\1`.

The first matching topic and a deliberately excluded suffix topic exist before
the Rust consumer starts. Only after observing a real record from the first
topic does the fixture create/produce the second matching topic. The same live
consumer discovers it and receives its record; every observed topic must be in
the selected set. Rebalance redelivery is allowed, not falsely labeled exactly
once. SIGINT must exit zero and the stdout reader must stop before cleanup.

The classic performance command then uses the same regex to consume two actual
records and exactly 17 payload bytes, with Thai/Buddhist date output. The Share
performance command uses a fresh earliest group to consume one actual record,
with Russian date output. For each route the public JDK SimpleDateFormat oracle
computes the expected month/era/year at the before/after timestamps. Product
execution is always the native binary; Java does not perform its formatting or
consumption.

Both the direct fixture and the Cargo ignored-test entry passed. Retained direct
evidence: `/tmp/kafka-native-operations-dz79n7nc`; `cleanup.json` reports passed,
broker exited, no forced cleanup; `consumer-cleanup.json` confirms reaped/stopped.
That run's binary SHA256:
`91cba82d7f5390da78ea02a8d18600b3b368b95133eea2b4a07a7027ca95f70a`.
The subsequent Cargo entry passed 1/1 in 29.88 seconds.

This proves the specified subscription/discovery and locale-routing paths. It
does not replace the separate UTF-16 pattern/split/LineMessageReader oracle or
claim an exhaustive regex, coordinator, permissions or rebalance matrix.
