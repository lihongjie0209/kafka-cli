# Controller reassignment with explicit broker data

The runtime remains one Rust binary. No Java/Python subprocess implements a
command. Java containers and Python dynamic-port allocation are fixture-only.

## Inputs and endpoint ownership

```sh
kafka --command-config controller.properties reassign \
  --bootstrap-controller controller1:9093,controller2:9093 \
  --broker-bootstrap-server broker1:9092 \
  --broker-command-config broker.properties generate \
  --topics-to-move-json-file topics.json --broker-list 1,2
```

The two properties files are independent. Omitting the broker properties file
means plaintext broker transport; controller credentials are never copied.
The same extra broker options apply to execute/verify/cancel/list.

Controller topology is never interpreted as broker topology. Without explicit
broker input, controller-native list/execute/cancel remain available within
their existing API boundary. Generate, completed-replica verification, RF checks,
throttle management and replica log directories require explicit broker input.

The fixed Kafka source for this audit is
`89ccd6a1260130e1a5ea83a0aa98a7d397482ace`:

* `core/src/main/scala/kafka/server/ControllerApis.scala:113-115` dispatches
  IncrementalAlterConfigs (44), AlterPartitionReassignments (45), and
  ListPartitionReassignments (46). These requests go directly to the controller.
* `ControllerApis.scala:741` processes incremental resource config operations.
  Cleanup deletes only the five throttle keys, including named offline broker
  resources. It does not replace a resource's entire configuration.
* `core/src/main/scala/kafka/server/KafkaApis.scala:205-206` dispatches
  AlterReplicaLogDirs (34) and DescribeLogDirs (35) on brokers. These requests
  use explicitly discovered broker endpoints, never a controller socket.
* Broker Metadata v2+ carries the cluster ID in the same response as assignments,
  membership and rack data. The supplemental path uses negotiated versions 2-8
  and disables topic auto-creation. Unsupported versions fail explicitly.

## Identity and reconnect boundary

Before accepting data or changing either endpoint, require nonempty equal
controller/broker cluster IDs. Replace user broker seeds with the verified,
sorted advertised broker membership. Subsequent hybrid metadata requests select
only that membership and validate each response's cluster ID. RF checks,
generation and verification use that checked response, rather than an unchecked
native metadata cache.

The controller session binds its first cluster identity and advertised member
addresses. Retry discovery uses those addresses; an identity change fails
without retry. The selected write connection receives its own DescribeCluster
check before a mutation. Log-directory writes and reads similarly check
Metadata on the exact broker TCP connection used for the following request.
The connection object does not transparently reconnect between those requests;
pool replacement requires another check. Auth/TLS errors are not leader retries.

This is peer identity validation, not distributed transactions or protection
against a malicious server claiming another cluster's ID. A concurrent legitimate
assignment change can still race planning and should be handled as Kafka's
normal administrative concurrency.

## Verification contract

Completion requires exact requested replica order, no active reassignment, and
for every explicit log directory a healthy current replica physically reported
in that target directory. Any future replica, missing current replica, wrong
directory or per-directory error prevents completion and automatic cleanup.
No-future alone never proves completion. Transport/auth failures return errors.

`scripts/test-controller.sh` contains the real Apache Kafka 4.3.1 exercise:
separate SCRAM broker input, RF rejection before throttle writes, broker5→6
migration, preserve/clear throttles, physical log-directory move, mismatched
cluster generate/execute/verify/cancel, real active cancellation, and API44
cleanup with broker6 paused. Negative cluster cases compare both assignments,
throttle sentinels and active reassignment snapshots. Config sentinels outside
the throttle keys must survive cleanup. No claims are made for other Kafka
versions merely because a schema version exists.

The directory fixture first sends an invalid target and requires the genuine
LOG_DIR_NOT_FOUND (57) failure plus an incomplete verify result. It writes 8 MiB
of records, starts a directory move at one byte/second, observes the broker's
actual future replica, and requires verify to remain incomplete without deleting
that throttle. It then raises the rate, checks both DescribeLogDirs and the
physical target directory, and permits automatic cleanup only after completion.
Unit coverage separately rejects wrong paths, future replicas and failed
directory results even when no other future exists.

## Local acceptance (2026-12-12, Linux non-musl)

* Apache Kafka 4.3.1 real fixture passed with independent SCRAM broker config.
  Generate and RF guard, actual broker5→6 migration, invalid logdir, observed
  future logdir, physical target completion and automatic throttle cleanup all
  passed. The final directory was `/tmp/broker-extra` in this run.
* Cross-cluster generate/execute/verify/cancel all exited nonzero with an explicit
  cluster mismatch. Each checked controller assignment `[6]`, wrong-cluster
  assignment `[7]`, both throttle sentinels and both active migration snapshots.
  The controller snapshot included a real blocked `cross-active` migration;
  the other cluster's original active set was empty and stayed empty.
* Real cancel while broker6 was paused restored `[5]`. Controller API44 deleted
  the paused broker's throttle keys; after unpause, broker5 and broker6 retained
  `background.threads=17`, and the topic retained `retention.ms=1234567`.
* The fixture also reran dynamic voter add/remove, a single mutation across
  controller leader failover, broker unregister, SCRAM create/auth/delete and
  invalid credential/iteration rejection.
* `cargo test --locked --all-features --lib --test cli --test offline_tools`:
  363 + 48 + 15 passed. This includes an exact-connection identity-change mock
  that observes no mutation request after the peer changes cluster ID, alongside
  the existing auth/TLS single-connection and identical leader-retry tests.
* `cargo fmt --check`, `git diff --check`, and
  `cargo clippy --locked --all-targets --all-features -- -D warnings` passed.

All commands used the independent `/tmp/kafka-controller-followup-target` target
directory. Local evidence: `/tmp/broker-input-fixture5.log`,
`/tmp/broker-input-regression2.log`, `/tmp/broker-input-clippy7.log`.

## Credential isolation follow-up

`scripts/test-controller-security.sh` now also starts one broker in the
SASL_PLAINTEXT controller case. Controller authentication is PLAIN/admin;
broker authentication is SCRAM-SHA-256/broker-user with a different password.
The same-cluster generate and verify path succeeds. Execute with a wrong broker
password, the controller properties file reused as broker properties, or no
broker properties file exits nonzero without changing broker throttles,
assignment `[5]` or the controller's empty active reassignment set. None of
the tested secrets appears in failure output.

The full existing SSL, SASL_PLAINTEXT and SASL_SSL matrix, all PLAIN/SCRAM
variants and wrong-password/wrong-CA cases passed again on 2026-12-12.
Evidence: `/tmp/controller-isolation.log`. All fixture containers were removed.

## Mixed directory results and reconnect follow-up

Verification now tracks unfinished explicit directories by topic/partition.
A failed directory for partition 1 leaves it incomplete without obscuring a
healthy completed partition 0. Cleanup still requires every requested partition
and directory to finish; an individual success cannot clear shared throttles.

The real 4.3.1 fixture sends one valid different-directory target and one invalid
target in the same operation. Execute exits nonzero and reports both the success
and error 57. Verify reports partition 0 complete and partition 1 incomplete,
retaining the logdir throttle. It restarts broker6 with persisted log files,
reconnects and validates the same per-partition results and actual target path,
then repairs partition 1. Only the fully completed repair clears the throttle.
The fixture broker formatter uses `--ignore-formatted` to permit an actual
process restart without replacing stored state.

The extended full controller fixture exited 0; evidence:
`/tmp/controller-partial-fixture.log`. Existing single-mutation controller
failover, both-cluster mismatch state preservation, real future directory and
offline broker cleanup cases also passed again. `cargo test --locked
--all-features --lib` passed 374 tests and strict all-target/all-feature clippy
passed (`/tmp/controller-audit-unit.log`, `/tmp/controller-audit-clippy2.log`).
