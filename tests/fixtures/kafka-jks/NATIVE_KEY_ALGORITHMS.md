# Native signing keys, PEM conversion and store digests

The common application TLS policy now selects OpenSSL for server-only TLS as
well as client identities. This covers server signing algorithms outside
rustls's signing/verification set. Existing public rustls APIs and the SDK's
default selection remain unchanged; JMX uses the additive shared transport API.
The controller agent owns JMX source and its real-query acceptance.

Ordinary unencrypted PEM file identities now use the same bounded memory
conversion as inline/encrypted PEM. Invalid or incomplete material fails before
connection. Native C configuration getters retain the original paths/values.
JKS key recovery also checks the selected key against its actual leaf public
key. Private PKCS8 material stays in zeroizing owned buffers; no runtime Java,
OpenSSL command, helper or plaintext conversion file is used.

PKCS8 v0 algorithms and attributes use native OpenSSL validation, preserving
the original store AlgorithmIdentifier. The attributes unit contains a genuine
PKCS9 friendlyName BMPString. The accepted signing-key test set is Ed25519,
Ed448, RSA-PSS and DSA, in addition to earlier RSA/EC acceptance. This does not
claim arbitrary PKCS8 v1/OneAsymmetricKey encodings or every provider key type.
Unsupported formats return errors; remaining encodings require explicit native
implementation/acceptance work rather than a permanent Kafka exclusion.

Store digest/PRF selection now uses bounded canonical OID decoding plus
OpenSSL's object/PRF registry instead of a partial SHA list. The native writer
and Java reader provide SHA224-MAC PKCS12 oracles. Independent OpenSSL PBES2
oracles cover HMAC-SHA224, SHA512/224 and SHA512/256; the Rust reader decrypts
them and compares the private-key SHA256 with Java's independently retrieved
key. Existing mandatory MAC validation, iteration/size/recursion bounds remain.

## Exact TLS evidence

`test-jks.sh --algorithms-only` verifies each of four signing keys through Java
JKS/JCEKS/PKCS12, native SHA224-MAC PKCS12 and unencrypted PEM: 20 combinations,
each with admin, acknowledged produce, exact consume and Rust protocol configs.
A successful RSA-PSS four-path control on the TLS1.3 listener adds one positive.
Wrong key passwords produce 16 refusals; DSA on that TLS1.3 listener produces
four TLS failures, independently confirmed in broker logs. DSA's TLS1.3 absence
is a protocol limit, not a missing SDK setter or failure of TLS1.2 DSA support.

`--server-key-only`, with `NATIVE_TLS_SERVER_KEY=ed448` or `dsa`, verifies a
server signing key without a client identity. Each case has four CA sources
(JKS, PKCS12, PEM file, inline PEM), all four CLI paths, and eight wrong-CA/
hostname refusals. DSA server TLS1.2 requires explicit modern DHE-DSS AES-GCM
cipher lists on both endpoints; OpenSSL DEFAULT omits DHE-DSS. The existing
`ssl.cipher.suites` property now maps to the native protocol connector through
the additive `TlsConfig::with_native_cipher_list` method. No default cipher list,
security level, global provider or process environment is changed. TLS1.3
ciphers retain their separate OpenSSL policy.

Both builds passed the frozen key matrix (21 positives /20 refusals), Ed448
server matrix (4/8) and DSA server matrix (4/8). Both ordinary authentication
(7/80 plus token lifecycle) and mTLS (4/32) regressions passed in each build.
Their logs are `/tmp/kafka-native-key-auth-{native,bundled}-regression.log` and
`/tmp/kafka-native-key-mtls-{native,bundled}-regression.log`.

Frozen acceptance artifacts:

* Native `/tmp/kafka-native-key-native-final3-frozen`, SHA256
  `4de314616ce0b5938d8ce51be1d42cad6b0189c58fcfffd128cb13fad3eb8f2a`.
* Bundled `/tmp/kafka-native-key-bundled-final-frozen`, SHA256
  `0e62fa5d419225feb79dfcc9959e6134a773eaa26552b82aeaa2d413088db4a8`.
* Fixture snapshot `/tmp/kafka-auth-n15-fixture-freeze`, script SHA256
  `0d211acebb5128b21e8338f0e1cc25fcbabbdc72d4312ae4ea1be9b848c2dba4`.
* Logs `/tmp/kafka-native-key-{native,bundled}-freeze-acceptance.log`,
  `/tmp/kafka-native-server-{ed448,dsa}-{native,bundled}-freeze.log`.
* External oracle exports `/tmp/kafka-native-key-{native,bundled}-final-oracle`,
  with Java private-key fingerprints and encrypted stores/PBES2 envelopes only;
  public client CA is included for JMX fixture reuse.
* Diff logs `/tmp/kafka-native-key-java-rust-{native,bundled}-freeze.log`.

Private-key fingerprints here belong to disposable synthetic test identities;
the product exposes no private-key fingerprint command. Frozen binaries precede
subsequent test/documentation-only changes. The final lib checks and strict
Clippy evidence are distinct from the network artifact hashes. Product commit
`1f17961ac3fbcb7d1857b4a1f07ceee4f05df01c` initially inherited two independently
owned `java_pattern` oracle findings. After merging their fixes from master,
revision `8741d677c05120aaf43087e74ee0435803b87e15` passed strict all-targets
Clippy and full lib tests in both default/native and bundled builds: 444 passed,
5 ignored each. Logs `/tmp/kafka-native-key-merged-{native,bundled}-alltargets.log`
and `/tmp/kafka-native-key-merged-{native,bundled}-lib.log`. This merged-tree
validation is distinct from the earlier frozen network binaries. All owned
fixture containers were removed. No local musl or publication.

The same binaries pass offline store initialization (14/11 each) and bundled
isolated-filesystem acceptance without shared libcrypto, libssl, legacy.so,
Java or an OpenSSL command. Logs `/tmp/kafka-native-key-offline-{native,bundled}.log`
and `/tmp/kafka-native-key-hermetic.log`. The ignored Java differential test can
be explicitly run with `NATIVE_KEY_ALGORITHM_ORACLE_DIR=EXPORT_DIRECTORY` and
`cargo test --lib java_key_algorithms_selection_matches_oracle -- --ignored`;
its ordinary ignored status is not counted as live acceptance.
