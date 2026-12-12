# JKS native support audit

Sun JKS v1/v2 native support was delivered in 8117df8 and merged into master.
The executed native/bundled four-success/80-negative matrix and supported scope
are documented in [the JKS fixture guide](../tests/fixtures/kafka-jks/README.md).
Runtime remains one Rust executable: Java/keytool are test oracles only.

This document preserves the initial dependency review and records the subsequent
configuration/lifecycle audit. It is not the global compatibility matrix.

Runtime dependency review found no Java, Python, keytool, helper process or
environment-variable workaround in JKS decoding or either TLS material path.
This audit adds no Cargo dependency or feature. The SDK's native/default and
bundled build/link choices remain those documented by
[native packaging](NATIVE_PACKAGING.md); one executable does not imply that
every native/default platform build is fully static. Build/archive tools and
test oracles are distinct from runtime dependencies.

## Implemented design and scope

`src/jks.rs` reads bounded genuine JKS stores and verifies their full digest;
`config::client_config` supplies in-memory PEM to librdkafka and `protocol_auth`
supplies in-memory DER to krafka. PEM alias normalization alone is not JKS
compatibility. Neither path creates a decrypted key file, calls Java or mutates
the process environment. Multiple keys require explicit `ssl.keystore.alias`;
only the selected key is decrypted. Native JCEKS and PKCS12 readers, with their
integrity, bounds and actual dual-build acceptance, are documented separately in
[native store formats](../tests/fixtures/kafka-jks/KEYSTORE_FORMATS.md).
PKCS#8 v0 algorithms/attributes now use native validation without stripping
AlgorithmIdentifier restrictions. Ed25519/Ed448/RSA-PSS/DSA now have separate
[real network and Java oracle evidence](../tests/fixtures/kafka-jks/NATIVE_KEY_ALGORITHMS.md),
including explicit DSA TLS1.2 cipher selection and TLS1.3 rejection. This is
distinct from arbitrary provider key/PKCS8 encoding support.

JKS v1/v2 contains trusted certificate entries and protected PKCS#8 private keys.
The store integrity check and Sun key protector use SHA-1 for legacy format
compatibility. Passwords must be encoded as Java UTF-16 code units in big-endian
order; aliases/type names use Java modified UTF-8. Store and private-key passwords
are distinct. OpenJDK's [JavaKeyStore](https://github.com/openjdk/jdk/blob/jdk-25-ga/src/java.base/share/classes/sun/security/provider/JavaKeyStore.java)
and [KeyProtector](https://github.com/openjdk/jdk/blob/jdk-25-ga/src/java.base/share/classes/sun/security/provider/KeyProtector.java)
define these details. Use them as interoperability references; do not copy GPL
source into this project. Filename extensions cannot distinguish JKS, JCEKS or
PKCS12 (Java's dual-format loader may accept PKCS12 under a JKS name).

## Pinned candidates reviewed

| Candidate | Benefit | Concrete concern | Decision |
| --- | --- | --- | --- |
| `jks = 0.3.3`, MIT, defaults disabled | Narrow read API; avoids optional PKCS12/RNG dependencies | Confirmed DER panic; raw declared-length allocations; byte-wise password expansion; ordinary UTF-8 alias parsing | Do not adopt unchanged |
| `keystore-jks = 1.0.0`, MIT OR Apache-2.0 | UTF-16 password handling, modified UTF reader, bounded input reads and constant-time digest comparison in reviewed paths | Mandatory keystore-crypto 1.0.0 has 44 direct crypto dependencies, including many unrelated ciphers/hashes; no narrow feature gate | Do not add full graph for JKS TLS |
| Small JKS-only reader using existing `ring` | Existing dependency supplies legacy SHA-1; no broad new crypto graph; bounded DER and entry parser have focused ownership | Requires bounded-input and Java interoperability tests | Implemented; executed scope in fixture guide |

Sources: [jks manifest](https://docs.rs/crate/jks/0.3.3/source/Cargo.toml.orig),
[jks decoder](https://docs.rs/crate/jks/0.3.3/source/src/decoder.rs),
[jks key protector](https://docs.rs/crate/jks/0.3.3/source/src/keyprotector.rs),
[jks password conversion](https://docs.rs/crate/jks/0.3.3/source/src/common.rs),
[keystore-jks source](https://docs.rs/crate/keystore-jks/1.0.0/source/src/lib.rs),
[keystore-crypto manifest](https://docs.rs/crate/keystore-crypto/1.0.0/source/Cargo.toml).
The second candidate's whole crate is not security-audited here; the observed
guards are not a claim that every path is safe. Neither project is rejected
merely because of its age or an SDK's lack of JKS APIs.

The jks 0.3.3 source reviewed here uses unchecked nested DER offsets in
`keyprotector::decrypt`; even a two-byte empty sequence reaches an out-of-bounds
index. Its decoder allocates a certificate/key vector directly from a u32 length
before checking available bytes; an outer file-size limit alone does not fix
this allocation behavior. `common::password_bytes` prepends zero to each UTF-8
byte, which differs from Java UTF-16 for non-ASCII passwords; its configurable
transform can address that part but does not repair the decoder. Disabling
default features still retains asn1-rs and its derive dependencies.

Reproduce the confirmed panic without modifying the CLI dependency graph:

```sh
JKS_AUDIT_TARGET_DIR=/tmp/kafka-jks-audit-target bash scripts/audit-jks-parser.sh
```

The fixture constructs a correctly integrity-signed single-key JKS with malformed
encrypted-key DER; loading succeeds and private-key recovery panics. The probe
catches that panic and asserts it, so a zero audit exit means the finding was
reproduced, **not** that the parser passed acceptance. The standard panic hook
prints the source line; no real credential material is used.

Crate archive SHA-256 reviewed:

```text
jks-0.3.3              e03966fd15eea3cb2886320a78d01e77f8aaeabd3fb01504ee6a2238876c23bc
keystore-jks-1.0.0     a72214217774aa0652b12114b57d5d6f3307316680135c87c42dfbd44a603e8d
keystore-crypto-1.0.0  05b019e8a79d49d154f0f5df31a973805a9fdc26ceb73ae14897cded07cd42ce
```

## Implemented boundaries and acceptance

1. Dispatch explicit JKS types by magic/version, keeping existing PEM behavior;
   reject JCEKS, PKCS12 and unknown types with specific errors until supported.
   Do not silently pass a JKS file to a PEM loader or disable verification.
2. Verify store integrity before trusting entries; use checked lengths, entry/
   certificate/key/total-byte limits, exact DER OID and full-consumption checks.
   Reject malformed timestamps/aliases/duplicate ambiguous key selection without
   panic or attacker-controlled allocation. Compare digests in constant time.
3. Convert trusted certificates and one selected key/chain in memory. Native
   librdkafka accepts `ssl.ca.pem`, `ssl.certificate.pem`, `ssl.key.pem`; krafka
   has additive in-memory TLS material support. Preserve `protocol_auth` and
   existing public constructors. Avoid secret temp files and process environment
   mutation. Erase decrypted key/password scratch buffers using existing
   zeroization facilities where available.
4. Keep store password and key password semantics distinct; support Java UTF-16
   passwords and modified UTF aliases. Specify deterministic multiple-key
   selection or reject ambiguity rather than silently choosing a key.
5. Java/keytool-generated test oracles must cover trust-only and mTLS identities,
   RSA/EC chains, v1/v2, empty/non-ASCII passwords, separate key/store passwords,
   wrong passwords, digest tampering, truncated/oversized nested lengths, unknown
   OIDs/types, alias edge cases and multiple keys. Fuzz arbitrary input with no
   panic and bounded memory. Then execute real native/bundled Admin/produce/
   consume/protocol positive and wrong-CA/wrong-key/missing-cert negative matrices.

The independent real JKS matrix covers four successful combinations and 80
negative checks per build, including non-ASCII passwords through the CLI's Java
properties decoder. The finite randomized parser corpus is not exhaustive fuzzing.
No claim of JCEKS/PKCS12 or arbitrary PKCS#8 algorithm support is made.

## Final configuration and lifecycle audit

The follow-up audit found and fixed concrete gaps, with local unit/CLI tests
rather than repeating the frozen whole authentication matrix:

- Equivalent PEM location aliases are accepted; different values conflict.
  SASL mechanism aliases compare case-insensitively and normalize to the native
  canonical property. Different representations (file/inline, JKS/explicit PEM)
  conflict even when their string values happen to match. No HashMap iteration
  order decides which trust source wins.
- PEM store-type metadata is consumed by the CLI, never forwarded as an unknown
  librdkafka property. Store-password properties require explicit JKS type;
  unsupported types cannot succeed by silently falling through to PEM.
- Explicit PEM CAs pin roots in the Rust transport. Empty or binary containers
  yielding zero PEM certificates are errors, rather than keeping system roots.
  Java PEM certificate-location aliases work in both transports.
- Direct user inline PEM and encrypted-PEM password options now use shared
  bounded OpenSSL parsing and key/leaf matching. Errors are redacted; private
  DER/PEM owned copies are zeroized. The protocol uses memory DER and an optional
  native TLS connector with mandatory hostname/peer verification and TLS >=1.2.
  Existing rustls public APIs/defaults are retained; the application selects
  native TLS for converted identities. C public getters retain their data,
  with Debug redaction and the documented external-copy ownership boundary.
  This does not change internal store builders. Token SCRAM and JKS TLS are independent
  layers and may be combined; tokenauth still requires SASL plus SCRAM.
- Verifiable producer now uses common auth conversion/validation, including JKS.
  Its existing file-over-CLI-default precedence is retained and regression-tested;
  normal client_config still makes its explicit bootstrap argument authoritative.
  This matches [Kafka 4.3.1 VerifiableProducer createFromArgs](https://github.com/apache/kafka/blob/4.3.1/tools/src/main/java/org/apache/kafka/tools/VerifiableProducer.java):
  defaults are installed before either selected configuration file is loaded.
  Repeated identical property names retain Java properties' last-value behavior;
  equivalent aliases are a separate normalization rule. The bundled librdkafka
  definition declares sasl.mechanism as an alias of sasl.mechanisms, with one
  mechanism rather than a list.
- Internal owned auth maps erase recognized passwords, secrets and private-key
  PEM on success/error, including skipped JKS password fields. Duplicate parsed
  secret entries are erased before replacement. Protocol-admin drops this map
  before awaiting a connection. SDK set/remove/extend and Drop erase displaced
  or retained recognized secrets; temporary successful FFI value buffers are
  zeroized. Debug and native setter errors remain redacted.

Ownership boundaries are explicit: public load_properties still returns an
ordinary caller-owned HashMap on success; its partially parsed owned secrets are
cleaned on error before ownership transfer. Borrowed protocol_auth cannot erase that caller's
map. Public get and config_map retain their original values/placeholder rules,
including raw key PEM from explicit accessors. Controller/storage/external
callers using these raw APIs own their copies. Parser scratch space, caller
clones and native/key-provider internals are not claimed to be universally
erased. Public certificate data is not classified as a private key.

Focused checks: config selection, equivalent/conflicting aliases, no-certificate
PEM rejection in both SDKs, token+JKS construction, verifiable file precedence,
secret cleanup, and twelve offline special-format rejections across native and
direct-controller CLI routes. All preserve the existing protocol_auth signature.
The twelve cases include unsupported types even when the supplied file is PEM,
JCEKS/PKCS12 bytes labeled JKS, and unsupported JKS versions. No broker, helper
runtime or product-range expansion is needed for these rejection tests.
