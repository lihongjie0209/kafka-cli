# Native Connect internal topics acceptance

Kafka 4.4.0 actual broker and official `org.apache.kafka.tools.ConnectInternalTopics`
oracle, executed with `verify_connect_internal_topics.py`. Product execution uses
the Rust binary only; Java is the dedicated test broker and differential oracle.

2026-12-12 evidence: `/tmp/controller-connect-internal-live.log`, dedicated broker
directory `/tmp/kafka-native-operations-1wqgf_8r`. Frozen debug binary SHA256:
`324e268df36fd420a3df5cc77d4df3ff5956be7727a83499029e66173b5b3eb1`.
Module/output implementation: d8e153e, ab80ab2, b8588ea; parent dispatch 044f6cd.

Both implementations passed real 25/1/5 partition creation with RF1 overrides,
compact policy and retention readback, case-preserved topic names, ignored config
partition override, and existing-topic assignment/config preservation (including
an existing noncompact offset topic). Native JSON and table output were checked.
Invalid topic/RF configurations left the complete topic set unchanged. Absent RF
properties defaulted to three and failed on the one-broker cluster. A later RF
failure preserved the already-created offset topic and did not create status.

The broker was restarted with a real SASL/PLAIN denied principal and authorizer.
Both attempts left the complete topic set unchanged. Official TopicAdmin's legacy
authorization fallback returned exit zero and claimed three existing topics;
native returned nonzero with three NOT_CREATED rows and explicitly unverified
existence. This is an intentional truthful-output difference, not equivalent
successful creation. Credentials were checked absent from captured native output.

CreateTopics can complete before broker Metadata visibility. The fixture waits
at most ten seconds for the exact topic, with query/protocol/auth errors fatal;
partition/RF/config assertions remain mandatory. The first run exposed that
fixture timing gap and was not counted as passing evidence.

Cleanup recorded `passed=true`, `broker_exited=true`, `forced_cleanup=false`.
Only the fixture's own dynamically allocated broker was stopped. No containers
or other workspaces were changed.

Seven exported-module unit tests and Rust 1.88 native library check passed (logs
`/tmp/controller-connect-internal-output-unit.log` and
`/tmp/controller-connect-internal-output-check188.log`). Whole-tree strict Clippy
at parent 90384ba found only the separately owned console test's
items_after_statements lint; no Connect lint was reported. This is debug/native
evidence, not a release or musl build. No live TLS or multi-broker Connect test is
claimed here.

## v0.3.0-rc.1 fixture configuration correction

Release run `49194222956`, job `151336279713`, reached the denied-native
case with a mixed Java/native worker configuration. The native client safely
rejected Java-only `sasl.jaas.config` before any broker authorization request;
the empty result therefore did not exercise the intended three NOT_CREATED
rows. This is a fixture configuration error, not evidence that the broker
authorized creation. The product's safe JAAS refusal remains unchanged.

The fixture now writes separate same-identity worker files: Java uses JAAS;
native uses username/password. Protocol, mechanism, broker principal and
authorization policy are unchanged. All original assertions remain: native
nonzero plus three NOT_CREATED rows with explicitly unverified existence,
Java's three legacy EXISTS messages, and exact whole-topic-set equality before
and after each denied attempt. Neither denial creates a new topic.

Only this fixture was rerun with the existing frozen CLI
`/tmp/kafka-gss-renew-06b500f-frozen`, source `06b500f`, SHA256
`93dce0a4348462ea9ce8b38443dbc21c3bbeda99204b77b9dc191c75c11e1096`,
and the persistent official Kafka 4.4.0 home. No local build, CI rerun or product
change was made. This is local fixture acceptance with that exact binary, not
a successful rerun of the Release job or a rebuild of source `ade0e18`.

All six stage summaries passed: native/original real creation/settings and
existing-topic preservation; native/original invalid/RF/partial results; and
both real authorization-refusal comparisons. Log:
`/tmp/kafka-rc1-connect-jaas-split.log`; private evidence:
`/tmp/kafka-native-operations-5wbbm_tr`.
Frozen script SHA256:
`f76340c6a48c7fab3a08d0ec46573f82e94420c18fffc5f5e17302a6bb1d4373`.
The credential guard passed. Cleanup records `passed=true`,
`broker_exited=true`, `forced_cleanup=false`; only the dedicated fixture broker
was operated on. No credentials or JAAS body are included in this evidence.
