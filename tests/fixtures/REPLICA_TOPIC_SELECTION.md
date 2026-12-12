# Replica topic selection differential

The native verifier now applies Kafka TopicFilter's normalization before
compiling the regex: Java trim characters (U+0000 through U+0020) at the ends,
commas to alternation, removal of ASCII spaces, then removal of leading/trailing
single/double quotes. Absolute beginning/end anchors implement Java
`String.matches` rather than Rust regex substring search, including when the
pattern enables multiline mode.

Upstream reference: Apache Kafka
`89ccd6a1260130e1a5ea83a0aa98a7d397482ace`,
`tools/src/main/java/org/apache/kafka/tools/filter/TopicFilter.java` and
`ReplicaVerificationTool.java`. This does not implement the entire Java Pattern
language; unsupported Rust-regex syntax still fails explicitly.

```sh
python3 tests/fixtures/verify_replica_faults.py --binary NATIVE_BINARY --kafka-home KAFKA_4_3_1 --topic-filter-only --keep
```

Or set `KAFKA_REPLICA_TEST_HOME` and run
`cargo test --test kafka_replica_faults_integration --locked -- --ignored --exact replica_topic_selection_against_real_brokers_and_original_tool --nocapture`.
The original offset/CRC fault fixture remains a separate test.

The passing test uses two real Kafka 4.3.1 brokers, RF2/ISR2 and three real topics:
`replica-frame-fault-proof`, `archived-replica-frame-fault-proof`, and `orders`.
Every topic has four acknowledged records, exact values consumed, and matching
physical log bytes on the two replicas. Python is a test-only frame proxy.
It records the topic names from native Fetch v12 and topic UUIDs from original
Fetch v18, resolving UUIDs with actual broker metadata.

| Input | Both implementations actually Fetch from each broker |
|---|---|
| `replica-frame-fault-proof` | only that exact topic, excluding its archived-prefix neighbor |
| `replica-frame-fault-proof,orders` | exactly those two topics |
| the same union wrapped in spaces, mixed quotes, tab and CR/LF | exactly those two topics |
| `frame-fault` | no matching topic and no Fetch |

All six positive invocations reach offset 4 with zero lag and the correct
partition count, then shut down on SIGINT. Native exits 0; the original exits
130. The no-match case retains existing CLI classifications: native usage exit 2,
original exit 1. This change does not silently change exit conventions.

Passing native binary SHA256:
`e2571da92c833840f4676d36b969388289903ebf4761871ae3271a999ef3521c`.
`selection-proof.json` retains every raw input, expected and observed per-broker
selection, metadata and per-replica disk hashes; `proxy-evidence.json` retains
real response bytes and Fetch versions. `cleanup.json` confirms all clients,
brokers, connections and proxy listeners were cleaned up. Twelve focused Rust
replica tests, strict all-target Clippy and format/diff checks passed.
