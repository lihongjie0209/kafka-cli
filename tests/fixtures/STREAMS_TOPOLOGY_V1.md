# Actual Kafka 4.4 full Streams graph

The official Kafka 4.4.0 binary archive was downloaded from
<https://downloads.apache.org/kafka/4.4.0/> and checked against its official
`.sha512` before extraction. Archive size: 135295923 bytes. SHA512:

```text
f5ceba8a265ab6bb2d68362b1f6859a95e15d60ef92ba83b43fdf065b557dc18e98d6383c15b9977320e25b3a2c8b6f11decb17b0fa6c0f163423793a0eb95cb
```

Local distribution: `/tmp/kafka-controller-4.4-download/kafka_2.13-4.4.0`;
download verification: `/tmp/kafka-controller-4.4-download/verification.json`.
The release announcement describes the topology plugin requirement:
<https://kafka.apache.org/blog/2026/10/22/apache-kafka-4.4.0-release-announcement/>.

```sh
PYTHONDONTWRITEBYTECODE=1 python3 tests/fixtures/verify_streams_topology_v1.py \
  --binary /path/to/kafka --kafka-home /path/to/kafka_2.13-4.4.0 --keep

KAFKA_OPERATIONS_TEST_HOME=/path/to/kafka_2.13-4.4.0 \
  cargo test --locked --features bundled --test kafka_streams_topology_v1_integration \
  -- --ignored --nocapture
```

## Actual graph and application evidence

The dedicated dynamic-port broker uses the official built-in
`org.apache.kafka.server.streams.InMemoryTopologyDescriptionPlugin`. This is a
test/reference plugin: it retains descriptions only in broker memory, not across
broker restart or coordinator failover. The fixture makes no durability claim.
It runs a 4.4 broker/application with the existing helper's 4.3-IV0 metadata
format; no storage implementation or metadata feature upgrade is needed for
the demonstrated API89 v1 graph. Actual advertised versions are recorded.

The test-only official Streams application has a real key-changing count
pipeline, repartition/changelog topics, and an optional materialized globalTable.
The optional globalTable leaves the earlier 4.3 workload invocation unchanged.
Three real input records commit offset 3 and produce red=2 output.

The broker advertises API89 v1 and actually returns AVAILABLE full topology.
Native `streams-groups describe --topology` contains 11 nodes: two task
subtopologies plus global source/processor, including SOURCE/PROCESSOR/SINK
types, source/sink topics, state store names and every successor edge. The
fixture compares complete canonical structures against both original 4.4
`StreamsGroupCommand --topology` and local `Topology#describe()`, not merely
node counts or API advertisement. Local DSL logical `colors-repartition` is
resolved to the actual application-prefixed topic after metadata confirms that
topic exists; all other graph fields remain exact comparisons. Global-store
display numbering is presentation-specific and excluded from that comparison.

After stopping the actual app, the full graph remains queryable. Restarting it
and appending red advances the count to 3 and commits input offset 4; the full
graph is unchanged. This demonstrates a functioning workload with real stored
description, rather than accepting an empty/missing group response as topology.

## Acceptance and limitations

`/tmp/controller-streams-topology-v1-final.log` exited zero. Retained evidence:
`/tmp/kafka-native-operations-g4jd0wnh`, including actual API versions, full native
graph, original text, local DSL, actual commits/output, stopped/restarted graphs
and `graph-proof.json`. Cleanup confirms app reaped and broker exited normally.
The earlier `/tmp/kafka-native-operations-kdovlanq` iteration exposed only the
expected logical-versus-physical repartition topic name in the fixture's local
DSL comparison; native and original graph contents already agreed.

Strict all-target/all-feature clippy passed in
`/tmp/controller-streams-v1-clippy.log`; rustfmt, Python syntax and diff checks
passed. No product codec defect was found, so this is fixture-only. Java/Python
are test workload/oracle tools; product administration remains the Rust binary.
The 4.3 broker's explicit v1-required error remains correct. This does not claim
graph support without a configured plugin, broker-restart persistence, all
versions, or global CI integration.
