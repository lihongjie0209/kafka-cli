# Mutual TLS matrix

The runtime is the Rust kafka executable. Docker, Bash, OpenSSL, Python3, jq and
ripgrep below are test fixture dependencies only.

```sh
CARGO_TARGET_DIR=/tmp/kafka-auth-target cargo test --locked --features bundled --test kafka_mtls_integration -- --ignored --nocapture
CARGO_TARGET_DIR=/tmp/kafka-auth-target cargo build --locked --bin kafka
bash scripts/test-mtls.sh /tmp/kafka-auth-target/debug/kafka
```

The fixture uses independent server and client CAs. Kafka trusts the client CA
and requires certificates on both SSL and SASL_SSL listeners. The client verifies
the server CA and localhost SAN. A legitimate client certificate has clientAuth
EKU and CN=alice; the wrong certificate has the same CN and matching private key,
but its issuer is an unrelated CA. Failure therefore exercises certificate trust,
not a nonexistent file, password error or ACL mismatch.

Every SSL-only, PLAIN/TLS, SCRAM256/TLS and SCRAM512/TLS combination must create
and describe a topic, produce and consume its exact message, and read broker
logger configuration via the pure Rust protocol transport. Missing client
identity and the wrong client certificate must fail in Admin, produce, consume
and protocol paths: 4 positive combinations and 32 negative checks per build.
Timeouts and credential/private-key disclosure fail the fixture. Certificate
validation remains enabled throughout.

Host ports are dynamically assigned by Docker before advertisements are written;
no controller host ports are bound. The container, anonymous volumes and private
key/certificate fixtures are removed on both success and failure.

Client identity input is PEM certificate plus an unencrypted PEM private key.
The Rust transport now explicitly rejects a certificate without its key or a key
without its certificate. Encrypted PEM, Java keystore formats, certificate
revocation and mTLS with older Kafka brokers are not verified by this fixture.
