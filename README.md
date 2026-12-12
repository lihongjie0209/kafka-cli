# kafka-cli

`kafka-cli` is a native Kafka command-line client written in Rust. It combines
the common Apache Kafka client and administration scripts behind one binary.

Current native implementation and acceptance status is tracked in
[the development matrix](docs/NATIVE_COMPLETION_STATUS.zh-CN.md).
OAuth assertion and Kerberos credential-lifetime acceptance remain in progress;
the current development tree is not identical to the latest release.

## Build

```shell
cargo build --release --locked
```

Both configurations build the patched librdkafka source included in this
repository. The default configuration uses its configure/make build and system
OpenSSL/zlib libraries; its librdkafka curl feature is disabled. `--features bundled` selects CMake, static curl and
vendored OpenSSL. A glibc build can still require other system shared libraries;
`bundled` does not mean a completely static executable. `Dockerfile.release`
contains the release build environment.

Native Kerberos is an explicit build feature:

```shell
cargo build --release --locked --features bundled,native-gssapi
```

It compiles the vendored MIT/Cyrus libraries into the executable; it does not
invoke `kinit` or require Java. Existing realm configuration may still be read
by MIT. Builds without this feature reject GSSAPI before client creation.
The Docker build uses the full native feature set and keeps the generated
license inventory; the glibc image is not a fully static/musl artifact.

Registry publication is disabled while local dependency patches are required.
Delivery consists of native binary and complete source archives; `cargo install`
from crates.io is not supported. See [native packaging](docs/NATIVE_PACKAGING.md)
for archive creation and standalone source verification.

The resulting executable is `target/release/kafka`. It supports Kafka client
properties through `--command-config`; command-line values take precedence.

## Examples

```shell
kafka --bootstrap-server localhost:9092 topics create \
  --topic events --partitions 3 --replication-factor 1

printf 'key\tvalue\n' | kafka --bootstrap-server localhost:9092 \
  produce --topic events --parse-key

kafka --bootstrap-server localhost:9092 consume \
  --topic events --from-beginning --max-messages 1 --json

kafka --bootstrap-server localhost:9092 share-consume \
  --topic events --group shared-workers --max-messages 1

kafka --bootstrap-server localhost:9092 groups list --output json
```

Destructive operations in the unified CLI preview their work unless
`--execute` is specified. Topic deletion follows Kafka's direct behavior for
compatibility.

## Command coverage

The binary exposes `topics`, `produce`, `producer-perf-test`, `e2e-latency`, `verifiable-producer`, `verifiable-consumer`, `consume`, `consumer-perf-test`, `share-consume`,
`share-consumer-perf-test`, `verifiable-share-consumer`, `replica-verification`, `dump-log`, `storage`, `groups`, `all-groups`,
`share-groups`, `streams-groups`, `streams-application-reset`, `configs`, `offsets`, `acls`, `reassign`, `delete-records`,
`leader-election`, `log-dirs`, `api-versions`, `cluster`, `client-metrics`,
`features`, `transactions`, `metadata-quorum`, and `delegation-tokens` command families. Run
`kafka <command> --help` for details.

Topic administration, production, consumption, group discovery/reset, topic,
broker and group configuration, offsets, record deletion, cluster ID and
endpoint discovery are implemented with librdkafka. Reassignment, log-directory
inspection, broker API-version discovery, leader election, ACL administration,
and broker unregistration use Kafka's native wire protocols; no Kafka JVM or
shell scripts are required at runtime.

Topic creation and partition expansion accept Kafka-compatible manual
`--replica-assignment` values. Consumer-group resets support earliest/latest,
absolute and shifted offsets as well as `--to-current`, `--to-datetime`, and
ISO-8601 `--by-duration` targets.

Share and Kafka Streams group management provide their original list,
describe, delete, reset-offsets, and delete-offsets actions. Streams describe
includes state, member task assignments, offset lag, and Kafka 4.4 topology
descriptions; tabular output is rendered through the shared table library.
The legacy Streams application reset workflow is also available: it guards or
force-removes active classic group members, resets input offsets, seeks
intermediate topics to their end offsets, and deletes only inferred Kafka
Streams internal topics. Use `--dry-run` before executing this irreversible
workflow.

The console Share consumer uses KIP-932 ShareFetch/ShareAcknowledge with
explicit acknowledgements. Successful records can be accepted (default),
released, or rejected, and formatter failures can be rejected without stopping
the process. Its formatter and JSON modes share the regular console consumer's
native output implementation.
`verifiable-share-consumer` emits Kafka system-test compatible JSON Lines for
startup, optional offset-reset configuration, records, acknowledgements and
shutdown, including cyclic accept/release/reject/renew patterns.
`share-consumer-perf-test` runs one or more Share consumers and preserves the
original seven-column CSV throughput summary, optional interval/per-consumer
statistics, timeout warning, and native connection metrics. Its compatibility
alias is `kafka-share-consumer-perf-test.sh`.
`consumer-perf-test` provides the corresponding classic consumer benchmark,
including topic/regex subscription, earliest/latest reset behavior, rebalance
and fetch-time accounting, the original ten-column CSV contract, and
librdkafka-backed fetch/socket tuning.
`producer-perf-test` preserves Kafka's payload-size/file/monotonic modes,
regex payload delimiters, fractional throughput throttling, deterministic key
distributions, warmup and steady-state summaries, transactions, delivery
latency percentiles, and native measured metrics. Its compatibility alias is
`kafka-producer-perf-test.sh`.
`e2e-latency` synchronously produces and consumes each generated record,
validates its key, value, ordered headers and null header values, and prints the
original average and percentile latency summary. It auto-creates a missing
single-partition topic and accepts both Kafka 4.2 named arguments and the
deprecated five/six positional argument form through `kafka-e2e-latency.sh`.
`verifiable-producer` emits Kafka system-test compatible JSON Lines for
startup, asynchronous delivery success or failure, shutdown, and final tool
statistics. It preserves finite or unbounded production, throughput limiting,
acknowledgement selection, repeating keys, value prefixes, record create-time
progression, and the deprecated producer properties file through
`kafka-verifiable-producer.sh`.
`verifiable-consumer` emits the corresponding classic consumer system-test
events for assignment/revocation, consumed batches, optional record data,
offset commits, startup, and shutdown. It supports classic and KIP-848 consumer
group protocols, static membership, reset policy, auto commit, and the original
`kafka-verifiable-consumer.sh` options.
`replica-verification` fetches each replica independently, compares record-batch
offsets and checksums up to the high watermark, and periodically reports the
maximum lag. Its compatibility alias is `kafka-replica-verification.sh` and
accepts the original `--broker-list` flag.
`dump-log` dumps local Kafka `.log` / `.index` / `.timeindex` segment files,
including batch headers, deep record iteration, and StringDecoder payloads.
It also dumps `.txnindex` (AbortedTxn v0) and producer `.snapshot` files
(ProducerSnapshot v1). Coordinator-specific decoders remain unsupported.
`storage` provides KRaft `random-uuid`, `info`, and `format` (writes
`meta.properties`; controller metadata dirs also get `__cluster_metadata-0/`
and `kafka-cli-bootstrap.residual.json`). It never writes a non-binary file
named `bootstrap.checkpoint` (Kafka reserves that name for BatchFileReader
data). Full RecordsSnapshotWriter snapshots, SCRAM bootstrap records, and
interactive metadata shell remain out of scope or partial.

## Authentication

PLAINTEXT, SSL, SASL/PLAIN and SASL/SCRAM are configured with standard Kafka
properties, for example:

```properties
security.protocol=SASL_SSL
sasl.mechanism=SCRAM-SHA-512
sasl.username=alice
sasl.password=secret
ssl.ca.location=/etc/ssl/certs/cluster-ca.pem
```

Secrets are passed directly to librdkafka and are never included in command
output.

## Compatibility aliases

Run `scripts/install-aliases.sh /path/to/kafka` to create `kafka-topics`,
`kafka-console-producer`, and the other supported Kafka-style names beside the
binary. The dispatcher also recognizes names ending in `.sh`.
