# Native JKS TLS and mutual TLS

Runtime is the Rust `kafka` binary only. Java is used exclusively by
`StoreOracle.java` to generate independent test stores; neither JDK, keytool nor
a helper process is called by production code. Decrypted keys and converted PEM
never become runtime files or log messages.

```properties
security.protocol=SSL
ssl.truststore.type=JKS
ssl.truststore.location=/private/truststore.jks
ssl.truststore.password=<store-password>
# Add these for mutual TLS:
ssl.keystore.type=JKS
ssl.keystore.location=/private/client.jks
ssl.keystore.password=<keystore-password>
ssl.key.password=<private-key-password>
# Required when the keystore contains more than one private key:
ssl.keystore.alias=<private-key-entry-alias>
```

The same properties work with SASL_SSL. The key password defaults to the
keystore password when omitted. Store passwords are required, including explicit
empty passwords, because integrity verification is never skipped. Select JKS
explicitly; existing PEM location properties keep their behavior. An explicit
JKS truststore pins its trusted entries rather than adding platform roots.
Explicit PEM CAs now pin roots too; a file with no PEM certificates is rejected.

Equivalent PEM location aliases are allowed; conflicting values are rejected.
SASL mechanism aliases accept equivalent case-insensitive values and normalize
to one canonical native setting. File/inline and JKS/explicit-PEM sources cannot
override each other. PEM `type` metadata is consumed locally. Store passwords
require an explicit JKS/JCEKS/PKCS12 type; formats are not inferred from a filename
or silently treated as PEM. Token SCRAM login and TLS stores are independent,
compatible layers. See [native store formats](KEYSTORE_FORMATS.md) for the new
readers and their separate default/bundled validation status.

Inline and file PEM identities, including encrypted keys, use bounded native parsing shared
by the C and Rust protocol entry points. The Rust protocol receives memory DER;
the C configuration retains its original public getter values. No interactive
password prompt, helper or plaintext conversion file is used. Internal store
memory builders remain supported. Verifiable
producer uses the same auth conversion while retaining file-over-default order.
See [shared PEM acceptance](PEM_AUTH.md) for the frozen dual-build evidence and
the additive public transport API used by other protocol clients.
For repeated identical property names the Java properties last-value rule is
unchanged. This is distinct from alias conflicts: equivalent aliases produce
the same normalized configuration, while contradictory sources are errors.

## Read-only scope and bounds

- Genuine Sun JKS magic `FEEDFEED`, versions 1 and 2. TrustedCertificateEntry
  accepts X.509. A single PrivateKeyEntry with a nonempty chain remains the
  default. Multiple keys require explicit `ssl.keystore.alias`; selection is
  case-insensitive and never depends on incidental iteration order. Missing
  aliases and certificate-only aliases fail. Only the selected private key is
  decrypted, using `ssl.key.password` (or the store password when omitted).
  Alias metadata is consumed locally and is not an unknown librdkafka property.
- Sun KeyProtector OID `1.3.6.1.4.1.42.2.17.1.1`, legacy SHA-1 format compatibility
  through existing ring. PKCS#8 v0 algorithms and attributes are validated by
  native OpenSSL while preserving the AlgorithmIdentifier. See the separate
  [native signing-key acceptance](NATIVE_KEY_ALGORITHMS.md) for Ed25519,
  Ed448, RSA-PSS and DSA real network/oracle evidence and exact limits. TLS backends
  still validate certificate DER, key internals, key/chain correspondence and
  peer trust. This implements a published Java format, not a new password cipher.
- Full store digest checked before entries are interpreted; constant-time digest
  comparisons use subtle. Correct Java UTF-16BE passwords, including surrogate
  pairs, and modified UTF-8 aliases are supported. Duplicate aliases are rejected
  case-insensitively. SHA-1 here is required by the legacy file format.
- Maximum 16 MiB store, 1024 entries, 1 MiB per certificate/protected-key blob,
  64 certificates per chain. All lengths are checked against input before
  allocating/copying; no recursion or attacker-directed unbounded allocation.
  Exact protected-key DER framing/OID/parameters and trailing input are checked.
- The JKS reader rejects other magic, unsupported versions, ambiguous stores,
  malformed modified UTF/DER and oversized/truncated data. Explicit JCEKS and
  PKCS12 types select their separate readers; a .jks filename does not make
  PKCS12 into JKS. Secret-bearing errors contain only fixed diagnostic reasons,
  never password or key contents.

CA/chain/key material is passed in memory: librdkafka receives ssl.ca.pem,
ssl.certificate.pem and ssl.key.pem; krafka receives additive DER builders. There
are no plaintext temporary key files and no process-environment workaround.
Password/key scratch buffers use zeroize. ClientConfig's retained sensitive
strings are zeroized on Drop; krafka's shared identity is zeroized when its final
owner drops. Native SDK/key-provider allocations remain under their own lifetime
management; this does not claim erasure of every internal third-party copy.
Internal owned auth maps, displaced SDK values and temporary successful FFI
buffers are also cleaned. Public load_properties/borrowed protocol_auth and
explicit accessor results remain caller-owned boundaries; parser scratch,
external copies and every provider allocation are not claimed to be erased.

rust-rdkafka Debug and setter errors are protected by the small
[local patch](../../../vendor/rdkafka/KAFKA_CLI_PATCH.md).
Public API compatibility is deliberate: get returns original values; config_map
keeps upstream's password placeholders and **raw ssl.key.pem value**. Explicit
callers must not log these accessor results. The CLI does not log them. Public
certificate data is not treated as a private key.

## Independent oracle and real broker acceptance

```sh
CARGO_TARGET_DIR=/tmp/kafka-auth-target cargo build --locked --bin kafka
bash scripts/test-jks.sh /tmp/kafka-auth-target/debug/kafka
CARGO_TARGET_DIR=/tmp/kafka-auth-target cargo test --locked --features bundled --test kafka_jks_integration -- --ignored --nocapture
CARGO_TARGET_DIR=/tmp/kafka-auth-target cargo test --locked --lib jks::tests
CARGO_TARGET_DIR=/tmp/kafka-auth-target cargo test --locked --test config_secret_redaction
CARGO_TARGET_DIR=/tmp/kafka-auth-target cargo test --locked --test auth_config_audit
NATIVE_SECRET_AUDIT_TARGET_DIR=/tmp/kafka-sdk-secret-audit-target bash scripts/audit-native-config-secrets.sh
CARGO_TARGET_DIR=/tmp/kafka-sdk-secret-audit-target cargo test --manifest-path vendor/rdkafka/Cargo.toml --features ssl --lib drop_cleanup_zeroizes_sensitive_strings_and_preserves_public_certificate
CARGO_TARGET_DIR=/tmp/kafka-jks-package-target cargo package --manifest-path vendor/rdkafka/Cargo.toml --allow-dirty --no-verify
CARGO_TARGET_DIR=/tmp/kafka-sdk-secret-audit-target cargo package --manifest-path vendor/rdkafka/Cargo.toml --allow-dirty --features ssl
```

The Java oracle creates genuine trust/key JKS files from ephemeral test-only
certificates. The broker consumes its separate PEM/PKCS12 identity, not the client
reader's output, providing an independent verifier. Per build:

| Client material | Admin | Produce | Consume | Rust protocol |
| --- | --- | --- | --- | --- |
| JKS trust-only, TLS | create/describe | exact record | exact record | logger configs |
| JKS trust + RSA key/chain, mandatory mTLS | success | success | success | success |
| JKS trust + EC key/chain, mandatory mTLS | success | success | success | success |
| JKS trust + RSA, non-ASCII key/store passwords, mTLS | success | success | success | success |
| Wrong truststore password, all four rows | reject | reject | reject | reject |
| Untrusted server CA, all four rows | reject | reject | reject | reject |
| Wrong keystore or key password, all three mTLS rows | reject | reject | reject | reject |
| Missing/untrusted client certificate, all three mTLS rows | reject | reject | reject | reject |

An additional RSA mTLS row supplies distinct non-ASCII key/store passwords,
including surrogate pairs, through actual Java properties escapes. This checks
the CLI entry point as well as the offline reader. The small
[properties decoder patch](../../../vendor/java-properties/KAFKA_CLI_PATCH.md)
preserves the public API and Java properties encoding; the baseline rejected
otherwise valid paired escapes.

Total: four successful combinations and 80 negative checks. Every timeout is a
failure; negative output is scanned for fixture passwords and private-key PEM.
Dynamic Docker mappings avoid controller ports; cleanup removes all fixture
containers, volumes and temporary files. Java/OpenSSL/Python/jq/rg are fixture
tools only. Optional JKS_ORACLE_EXPORT_DIR exports only base64 **encrypted
synthetic test** stores for parser fixtures, never runtime key material.

Checked-in base64 oracle files contain encrypted synthetic RSA/EC keys and public
test certificates. They exercise non-ASCII store/key passwords and emoji aliases;
the parser never uses their certificate validity dates for offline tests. Unit
tests also cover wrong passwords, v1 trusted entries, integrity tampering,
valid-integrity malformed key DER, truncation, oversized counts/blobs, duplicate
aliases, unsupported formats, modified UTF and a randomized bounded-input corpus.
This is a finite corpus, not a claim of exhaustive fuzzing.

## Explicit multi-key selection

`MultiKeyOracle.java` loads the existing encrypted Sun JKS test oracles and
writes an encrypted two-key store. Java independently retrieves each alias and
exports SHA256 fingerprints of the private PKCS#8 and certificate DER, without
writing plaintext key bytes. Rust tests compare the selected RSA/EC material to
those fingerprints, including case variants, distinct key passwords, missing
aliases, certificate-only aliases and wrong passwords. This extends explicit
selection; it does not claim Java KeyManager's automatic multi-key negotiation.

```sh
java tests/fixtures/kafka-jks/MultiKeyOracle.java tests/fixtures/kafka-jks /tmp/jks-alias-oracle
bash scripts/test-jks.sh /path/to/kafka --alias-only
```

The separate real alias fixture checks RSA and EC selections through admin,
produce, consume and Rust protocol configs (2 successful combinations), plus 28
negative checks for absent selection, missing/certificate aliases, another key's
password, wrong store/key passwords and an untrusted selected certificate. It
uses fresh Java-generated multi-key stores and mandatory client authentication.
In this fixture, an acknowledged record precedes describe so a controller's
CreateTopics response is not mistaken for broker metadata visibility.
