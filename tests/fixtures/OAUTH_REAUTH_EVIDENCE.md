# OAuth assertion and reauthentication evidence

Product freeze: `d3a347273b3bc8ab63b0971a6e1ed8eac5a614ad` (parent
`fa92728`), after the isolated scheduler correction `7a8509e` (parent
`705f59c`). Fixture baseline: `95c8d107da74e9aed1d840a0da9abc3c6014aa68`.
This follow-up changes only test instrumentation, session configuration and
evidence. It does not change C/SDK authentication, retry policy or token checks.

## Feature and artifact boundary

Both builds have **native-gssapi disabled**: default features `[]`, bundled
features `[bundled]`. GSS-enabled acceptance belongs to its separate matrix.
All commands use the auth worktree's `target/native-completion-auth`, two Cargo
jobs and development/test debug information disabled. No musl or release build.

| Artifact | SHA256 |
| --- | --- |
| `/tmp/kafka-oauth-final-native-frozen` | `5cae636975b2daf42922e2b41c485d072f3d932fc1934da3fda31a6d3434508d` |
| `/tmp/kafka-oauth-final-bundled-frozen` | `ec9ad62818d0ce64fcbf13f85f7ef153dee82a9e17a33af20f99f2a067a0b044` |
| `/tmp/kafka-oauth-native-refresh-final5s2` | `6c92dc1fe72ab8872caa4d9668fbdedd51411ffa94545c8686d483b36231bb2c` |
| `/tmp/kafka-oauth-bundled-refresh-final5s2` | `483148f45ff6cab54524011e0326c5e3cf9f2814c7893dd0390bb0a9319e5286` |

## Preserved one-second failure and cause

With the same final fixture and one-second session, both the current binary and
the earlier pre-GSS `/tmp/kafka-oauth-broker-refresh-native-second` fail their
healthy-after assertion. The old successful observation is not a reproducible
acceptance result and is superseded by these controlled failures:

* Pre-GSS: `/tmp/kafka-oauth-pregss-same-session.log`, evidence
  `/tmp/kafka-native-oauth-a3dwdxak/refresh-sdk.log`.
* Current typed delivery: `/tmp/kafka-oauth-native-stage2-network.log`, evidence
  `/tmp/kafka-native-oauth-faqm0_16/refresh-sdk.log`.
* Full default/bundled runs also fail at the original native healthy-after
  assertion: `/tmp/kafka-oauth-final-native-matrix.log` and
  `/tmp/kafka-oauth-final-bundled-matrix.log`.

The diagnostic producer first delivers successfully, later reports native
`Authentication` / `AllBrokersDown` events and `MessageTimedOut` delivery. Static
stage labels show reauthentication, successful authentication and repeated
connection teardown. HTTP issuance at t0/t26 alone is not broker acceptance.
The test-only wrapper delegates all validation to Kafka's official validator
and records only accepted/rejected labels and numeric lifetime metadata.

Exact server evidence: official `kafka-clients-4.4.0.jar` SHA256
`9e4514622675f9b24c83373d0d5b35dd7a4dba34bad69762fe90a9e54cfb71de`.
Run `javap -classpath '<Kafka home>/libs/*' -c -p
org.apache.kafka.common.network.KafkaChannel`. In
`maybeBeginServerReauthentication(NetworkReceive, Supplier<Long>)`, bytecode
offsets 54–68 compare the elapsed time since `lastReauthenticationStartNanos`
against **1000000000 ns** and return false when shorter. Full javap output:
`/tmp/kafka-oauth-kafka44-channel-javap.log`, SHA256
`24632e74d3d07278155d7d951620daeade53eb59724fb785db903968f2a19409`.

Client evidence: `vendor/rdkafka-sys/librdkafka/src/rdkafka_broker.c`,
`rd_kafka_broker_start_reauth_timer`, lines 6122–6138; line 6137 schedules
`connections_max_reauth_ms * 900 /* 90% * microsecond*/`. File SHA256
`228271f55ba611c93c4507e3f8be3e2fdc8510196370c45b85f58ddfcd58a19b`.
Thus a one-second fixture schedules repeated starts approximately 900 ms apart,
below the server's minimum. The five-second fixture schedules approximately
4.5 seconds apart. This is a fixture correction, not evidence that arbitrary
one-second production sessions work.

## Matrix scope

The unchanged frozen CLI binaries each completed **216 positive / 136 negative**
CLI cases plus **six actual Java retriever oracle cases**, before the one-second
refresh stage failed. Their evidence directories are
`/tmp/kafka-native-oauth-hk42mc3q` (default) and
`/tmp/kafka-native-oauth-gqoytuqn` (bundled). Each driver traceback is specifically
at the final refresh assertion; prior CLI assertions all completed. Do not call
these original whole-driver invocations successful.

The 27 positive sources cover static/file/file URL, Basic/raw or encoded/Post,
issuer HTTPS/mTLS, signed client assertions and JWT bearer, template/file
precedence, RSA/EC/EdDSA and RSA-PSS, inline/encrypted PEM, and assertion issuer
mTLS. Each runs Admin/produce/consume/Rust protocol on SASL_PLAINTEXT and
SASL_SSL. Negatives cover JWT validation, issuer credentials/CA/client cert and
12 assertion construction/validation errors across those same four operations
and two transports. This replaces neither historical basic 64/40 evidence nor
GSS-enabled acceptance with a larger unsupported claim.

The independent corrected refresh driver deliberately uses
`--sources diagnostic-none --skip-negative`: its CLI count is **0/0**, not a
rerun of 216/136. Its fixture source freeze is
`/tmp/kafka-oauth-refresh-final5s2-fixture`. It retains 32-second JWTs, zero clock
skew, mandatory successful producer delivery and Admin writes after refresh,
broker acceptance of updated token lifetimes for both SDKs, forced issuer
denial followed by real expiration and failed delivery/operations, rejected
topic absence, shutdown HTTP cessation and subsequent recovery. Native
background reauthentication is checked before healthy delivery; the Rust
protocol's idle connection uses its refreshed credential on its next actual
operation, after which broker acceptance is checked.

Only fixed diagnostic labels, enum error codes and public fixture lifetime
numbers are emitted. JWTs, provider error text, native reason strings, private
keys and credentials are never diagnostic output. The server validator wrapper
is a Java test oracle, not a runtime dependency or alternate validation policy.

## Corrected five-second final results

| Build | Log | Private evidence | Real SDK test |
| --- | --- | --- | --- |
| Default | `/tmp/kafka-oauth-native-refresh-final5s2.log` | `/tmp/kafka-native-oauth-pin7ndqn` | 1 passed, 78.24 s |
| Bundled | `/tmp/kafka-oauth-bundled-refresh-final5s2.log` | `/tmp/kafka-native-oauth-l4i03f69` | 1 passed, 73.08 s |

Both `refresh-sdk.log` files show `healthy-before` and `healthy-after` delivery
accepted, expired delivery `MessageTimedOut`, expired native Admin
`OperationTimedOut`, and final test success. Protocol success/failure, updated
broker token acceptance, shutdown and recovery are mandatory assertions in that
same test. Each `oauth-refresh-readback.json` records three successful Admin
writes and one expired failure for each SDK, background HTTP refresh without
application polling, and HTTP cessation after shutdown. The driver separately
checks the two rejected topic names are absent via unauthenticated fixture
Admin readback. `cleanup.json` records `broker_exited=true` and
`issuer_exited=true` for both; no Docker containers are used by this fixture.

Frozen driver SHA256:
`0137039f115d9d287fb329dc735e684f0f06713ae7894efac4102a0c79159f13`.
Frozen Rust test source SHA256:
`e3b11bdc6a2f053ddfeeee18e0859eb9f7a6375686b96841707e8fa35d973f22`.
Frozen validator wrapper SHA256:
`d929985e86bbf869f92c8deb214c106b675574450a6367e5f474de5be1cd5e83`.
Run the driver with `--binary`, `--kafka-home`, `--sources diagnostic-none`,
`--skip-negative`, and the corresponding `--refresh-test-binary` above.

Targeted strict Clippy passes default and bundled:
`/tmp/kafka-oauth-{native,bundled}-refresh-final5s2-clippy.log`.
`rustfmt --edition 2024 --check tests/oauth_broker_refresh.rs` and
`git diff --check` pass. The preexisting java-properties lifetime warning is a
dependency warning, not a new allow or a suppressed root lint.
