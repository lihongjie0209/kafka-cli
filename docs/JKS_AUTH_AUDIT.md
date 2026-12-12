# JKS native support audit

This initial audit's findings are preserved below. The subsequent bounded native
implementation and its executed scope are documented in
[the JKS fixture guide](../tests/fixtures/kafka-jks/README.md).

Scope: trust anchors and TLS client private keys in genuine JKS, keeping one
Rust executable at runtime. This is a dependency/source audit and reproducible
parser probe, not delivered JKS CLI support. Cargo.toml/Cargo.lock and production
auth code are unchanged. Java/keytool may generate test oracles only.

## Current gap and feasible design

`config::client_config` currently maps Java truststore/keystore location names
to PEM locations; `protocol_auth` uses PEM paths too. This normalization does
not parse a JKS container. Therefore current PEM success must not be presented
as Java JKS compatibility. Native implementation is feasible; no Kafka wire
change or external runtime helper is needed.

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
| Small JKS-only reader using existing `ring` | Existing dependency supplies legacy SHA-1; no broad new crypto graph; bounded DER and entry parser can have focused ownership | Local parser needs malformed-input and Java interoperability testing plus review | Preferred implementation direction after this audit |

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

## Implementation boundaries and acceptance before shipping

1. Dispatch explicit JKS types by magic/version, keeping existing PEM behavior;
   reject JCEKS, PKCS12 and unknown types with specific errors until supported.
   Do not silently pass a JKS file to a PEM loader or disable verification.
2. Verify store integrity before trusting entries; use checked lengths, entry/
   certificate/key/total-byte limits, exact DER OID and full-consumption checks.
   Reject malformed timestamps/aliases/duplicate ambiguous key selection without
   panic or attacker-controlled allocation. Compare digests in constant time.
3. Convert trusted certificates and one selected key/chain in memory. Native
   librdkafka accepts `ssl.ca.pem`, `ssl.certificate.pem`, `ssl.key.pem`; krafka
   needs additive in-memory TLS material support. Preserve `protocol_auth` and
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

Remaining gap: the reviewed implementation direction is not yet a JKS runtime
feature. No claim of JKS login coverage is made by the existing PEM/token/mTLS
matrices. The next change should implement only this bounded read/decrypt scope,
with its independent interoperability/security evidence, rather than importing
all keystore formats or requiring a Java runtime.
