# Kafka 4.4 explicit unstable metadata format

The runtime implementation is Rust. `unstable.feature.versions.enable=true`
in the supplied server properties permits metadata level **34**, whose actual
Kafka 4.4 JAR name is **4.5-IV0**. When that flag is true and no release/metadata
override is specified, format selects 34, matching the official tool. Explicit
production choices remain authoritative. Absent/false keeps the production
guard and the previously documented conservative native implicit versions.
That pre-existing disabled-mode default policy is not a JVM restriction or a
claim of default-version equality with Kafka 4.4 (whose default is 33).

Unknown metadata 35 / 4.5-IV1 and nonexistent feature levels remain rejected.
The six production features in this official release have equal latest testing
and production levels. Public enum `test.feature.version` exists, but the actual
StorageTool format and dependency CLI reject it, even with unstable mode enabled.
Public enum visibility alone is not counted as runnable CLI support.

The unmodified Apache Kafka 4.4.0 distribution is the test oracle. Its clients
JAR embeds `version=4.4.0`, `commitId=1156b2752aaa28ea`. The committed corpus
records SHA-256 hashes of the actual tool/metadata/server-common JARs.
Oracle helper and fixture are Apache-2.0 project code using public Kafka APIs;
Java/Python are development/test dependencies, never storage runtime proxies.

## Executed acceptance

- **16** native/official format cases match success/refusal and actual
  `BatchFileReader` feature maps. Cases cover both metadata selectors, implicit
  unstable default, explicit production/minimum metadata, boolean parsing,
  unknown versions/levels, unsupported test features and conflicting selectors.
  Refusals leave no misleading native formatted directory or completion marker.
- The official reader requires an actual binary checkpoint/snapshot; it cannot
  substitute latest-version defaults for a missing file or accept residual JSON.
- Official Kafka 4.4 starts on Rust metadata 34, then native topic creation,
  production and consumption succeed. The official topic reader confirms it.
- Three Rust-formatted controllers agree on voter UUIDs; a separately
  Rust-formatted controller joins the quorum, restarts and catches up, and
  participates in the majority after controller 1 stops. Official quorum output
  confirms the membership. Every server has the explicit unstable property.

```sh
python3 -B tests/fixtures/verify_storage_unstable.py \
  --binary TARGET/debug/kafka --kafka-home KAFKA_4_4_HOME --keep \
  --export-corpus CORPUS.json
python3 -B tests/fixtures/verify_storage_quorum.py \
  --binary TARGET/debug/kafka --kafka-home KAFKA_4_4_HOME \
  --release-version 4.5-IV0 --unstable-feature-versions --keep
```

## Binary/source freeze binding

The full 16-case/reader/broker and five-node quorum acceptance used:

- Binary SHA-256 `b83a18236ae9c7cdf0dfd96568b43da8cd98230f7f867c74d757f48bc90316a2`.
- Storage source SHA-256 `05000f5bb12ca40f69265b78f47cf53213201553d614ec95ac36be7c13d56eae`.

The final storage source differs only by equivalent `if_not_else` normalization.
After merging the parent's HTTP lint fixes, the fresh binary was rechecked with
official guard/explicit-version/default-version readers and actual broker
startup/produce/consume (`--smoke`), without repeating the five-node matrix:

- Final binary SHA-256 `16fc1d11d3df9b39132e722e946415ebc0662a57b97d17c6e8ca01a80bb9f711`.
- Final storage source SHA-256 `2e5c1425648271b88dbf6414fe3e21897fdd56802e051f13759804d31c497f01`.

Local checks: 16 storage library tests passed; 23 focused integration tests
passed, including all four new unstable tests and the frozen actual-JAR corpus.
After merging master through `dbb2536`, bundled all-target strict Clippy and
`cargo fmt --check` passed. The dependency's existing lifetime warning remains
outside the package's strict lint diagnostics.
The native tests run with empty PATH and without JAVA_HOME. Reader/broker/quorum
results are local evidence, not a remote CI run or exhaustive version/topology
cross product. No musl build or publication was performed.
