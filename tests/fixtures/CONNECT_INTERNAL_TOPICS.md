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
