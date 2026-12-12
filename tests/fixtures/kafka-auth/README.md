# Authentication matrix

Run from the repository root with Docker, OpenSSL, jq, ripgrep and Python3:

```sh
CARGO_TARGET_DIR=/tmp/kafka-auth-target cargo build --locked --bin kafka
scripts/test-auth.sh /tmp/kafka-auth-target/debug/kafka
CARGO_TARGET_DIR=/tmp/kafka-auth-target cargo test --locked --test kafka_auth_integration -- --ignored --nocapture
```

For a native bundled build (no musl or release publication):

```sh
CARGO_TARGET_DIR=/tmp/kafka-auth-target cargo build --locked --features bundled --bin kafka
scripts/test-auth.sh /tmp/kafka-auth-target/debug/kafka
```

The script starts one dedicated Kafka 4.3.1 KRaft broker with independent
TLS, SASL_PLAINTEXT and SASL_SSL listeners. It formats real SCRAM bootstrap
credentials, generates a private CA and DNS-only localhost certificate, uses
temporary host ports and removes its container, anonymous volumes and certificates
on exit. Set KAFKA_AUTH_IMAGE to test a compatible Kafka image. Credentials are
public disposable fixture values, never production credentials.

| Transport | Mechanisms |
| --- | --- |
| SSL | TLS only |
| SASL_PLAINTEXT | PLAIN, SCRAM-SHA-256, SCRAM-SHA-512 |
| SASL_SSL | PLAIN, SCRAM-SHA-256, SCRAM-SHA-512 |

Every combination must create and describe a topic, produce and consume the exact
message, and query the pure Rust protocol transport used for APIs absent from
librdkafka (API versions and broker logger configs). SASL combinations must
reject wrong passwords and ACL-denied operations in Admin, producer, consumer and
protocol paths. TLS combinations must reject an unrelated CA and an IP address
absent from the certificate SAN in Admin, produce, consume and protocol paths. A timeout is a
test failure, not an acceptable negative result. Negative output is checked for
both the correct and incorrect passwords and the fixture token signing secret.

The final SCRAM-SHA-512/TLS session creates, renews, describes and immediately
expires a delegation token, then verifies that its ID disappeared. The token's
HMAC is kept in temporary files/variables and is never printed by the script.
TLS certificate and hostname verification stay enabled; the explicit SCRAM
channel-binding opt-out is required because Kafka does not support SCRAM-PLUS.

This suite covers broker protocol operations, not controller listener bootstrap,
mutual TLS identity, JKS stores or token-based SASL login. CA and client identity
configuration preservation also has a unit regression test in src/config.rs.
