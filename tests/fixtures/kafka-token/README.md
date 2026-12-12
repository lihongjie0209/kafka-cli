# Delegation-token authentication

Runtime: one Rust executable, including its native SDK/protocol transports.
Docker, Bash, OpenSSL, Python3, jq and ripgrep are test fixture tools only.

For an issued token use these client properties (the HMAC remains base64 text):

```properties
security.protocol=SASL_SSL
ssl.ca.location=/path/to/server-ca.pem
sasl.mechanism=SCRAM-SHA-512
sasl.token.auth=true
sasl.username=<TOKEN_ID>
sasl.password=<TOKEN_BASE64_HMAC>
```

Both SCRAM-SHA-256 and SCRAM-SHA-512 are supported over SASL_PLAINTEXT and SASL_SSL.
The normal Admin, produce and consume commands use patched librdkafka;
protocol-based commands and Share clients use patched krafka. The same flag
controls the Kafka tokenauth SCRAM extension in both. It defaults to false;
invalid boolean values and non-SCRAM token configurations are rejected without
echoing credentials. Existing public constructors and commit APIs are unchanged.

## SDK audit and local patches

Stock krafka 0.14.0 and librdkafka 2.12.1 construct a client-first message containing
only username and nonce. Neither exposed the tokenauth extension at this baseline.
This is a client interface gap, not a Kafka limitation. The local patches add this
extension to the signed transcript, preserving the established SCRAM cryptography.
See vendor/krafka/KAFKA_CLI_PATCH.md and vendor/rdkafka-sys/KAFKA_CLI_PATCH.md for
source checksums, functional deltas, license retention and upgrade instructions.

The default rdkafka-sys path builds its vendored librdkafka statically via Make;
bundled uses CMake and vendored OpenSSL. Dynamic linking/pkg-config of a system
librdkafka is not enabled by the project's features. Native default builds need
a C/C++ toolchain, Make, pkg-config and OpenSSL/zlib development files; bundled
also needs CMake and the standard vendored-OpenSSL build tools. Upstream native
Make version/linker utilities use Python3 at build time, as in the upstream SDK;
these build assets are never CLI runtime
helpers. No modified library is installed into the system.

Verification must include Cargo's selected local package path, static SDK link
directives, readelf/ldd showing no librdkafka shared dependency, a defined
rd_kafka_conf_set symbol, native configuration read-back of sasl.token.auth=false
by default and true when set, and actual token logins. Merely having a vendor
directory is not acceptance evidence.

## Real broker matrix

```sh
CARGO_TARGET_DIR=/tmp/kafka-auth-target cargo test --locked --features bundled --test kafka_token_auth_integration -- --ignored --nocapture
CARGO_TARGET_DIR=/tmp/kafka-auth-target cargo build --locked --bin kafka
bash scripts/test-token-auth.sh /tmp/kafka-auth-target/debug/kafka
CARGO_TARGET_DIR=/tmp/kafka-auth-target cargo test --locked --lib config::tests::native_token_auth_defaults_to_false_and_reports_the_configured_value
readelf -d /tmp/kafka-auth-target/debug/kafka
ldd /tmp/kafka-auth-target/debug/kafka
```

The single Kafka 4.3.1 fixture issues and renews a genuine token using the issuer's
ordinary SASL credentials. It does not register the token ID as a normal SCRAM
user. Four protocol/mechanism combinations then create/describe a topic, produce
and consume an exact record, and query logger configs using the Rust protocol
transport. It rejects wrong HMACs in all four paths, disabled tokenauth in Admin
and protocol paths, and token-authenticated create/describe management requests.
After issuer-driven expire, all four login paths must fail using fresh sessions.
Per build: four successful combinations and 48 negative checks, including strict
DelegationTokenRequestNotAllowed assertions. Passwords, HMACs and signing-secret
markers are checked for output disclosure. Every timeout is a test failure.

The ordinary seven-combination password matrix and mTLS matrix must also pass
after SDK patching, because default tokenauth=false must preserve their behavior.
All fixtures use dedicated dynamically mapped ports and remove containers,
anonymous volumes, certificates and token files on exit.

## Concrete broker boundaries

- Tested: original authenticated issuer credentials may create/renew/expire;
  delegated token sessions cannot create or describe tokens, with the broker's
  actual DelegationTokenRequestNotAllowed result preserved.
- Tested: wrong HMAC, missing tokenauth extension and explicitly expired tokens
  cannot authenticate fresh connections. Missing extension is not silently
  simulated by creating a normal password user for the token ID.
- Broker prerequisites: enable the SCRAM mechanisms and configure the same
  delegation.token.secret.key on brokers/controllers. These requirements are
  documented by [Kafka's authentication guide](https://kafka.apache.org/44/security/authentication-using-sasl/);
  disabled-secret/disabled-mechanism fixtures are not claimed as executed here.
- Expiry tests create new connections. Existing long-lived sessions depend on
  the broker's reauthentication policy; immediate disconnection is not claimed.
- Token+mTLS is independently covered by [TOKEN_MTLS.md](TOKEN_MTLS.md).
- Dedicated-controller token login/API scope has separate verification in
  [CONTROLLER_TOKEN.md](CONTROLLER_TOKEN.md). Kafka versions other than 4.3.1
  remain unverified, without implying a server limitation.
