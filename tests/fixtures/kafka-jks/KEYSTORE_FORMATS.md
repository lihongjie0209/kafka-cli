# Native JCEKS / PKCS12 TLS materials

The runtime uses Rust and native libcrypto, with no Java, keytool, OpenSSL command,
helper process or plaintext private-key conversion file. Select `JCEKS` or
`PKCS12` explicitly through `ssl.truststore.type` / `ssl.keystore.type`, with the
corresponding location and password. `ssl.key.password` defaults to the store
password. Explicit empty passwords are preserved. Multiple identities require
`ssl.keystore.alias`; missing/certificate-only aliases fail. Only the selected
key is decrypted, and its certificate public key must match. PKCS12 alias and
localKeyId metadata participate in leaf selection; issuer names and actual
certificate signatures determine the supplied chain.

The existing C and Rust transports receive the same in-memory CA/chain/PKCS8
material. Store metadata is consumed locally. No public rdkafka getters or
`config::protocol_auth` signature were changed. Private buffers and native FFI
output are zeroized; public certificates remain public data.

## Explicit scope and resource policy

* JCEKS: genuine `CECECECE` v1/v2, trusted X.509 and PrivateKeyEntry. Store SHA1
  integrity is checked before entries; SunJCE MD5/3DES protection is decoded
  using native digest/cipher implementations. Its private-key password must be
  ASCII, as required by the tested SunJCE provider. Store passwords use Java
  UTF16BE and can contain non-ASCII/surrogate pairs.
* PKCS12: definite-length DER PFX v3, mandatory integrity MAC (never skipped),
  authenticated Data/EncryptedData safes, key/shrouded-key/certificate bags and
  bounded nested SafeContents bags. Mac/password derivation, PBKDF2 and ciphers
  run through native libcrypto. `parse2` is not used to pretend multi-key support.
  The Java corpus proves modern PBES2/AES and legacy SHA1/RC2-40/3DES envelopes;
  native OpenSSL writer oracles additionally prove empty/Unicode/paired-surrogate
  passwords. Correctness of every historical Java provider or arbitrary BER
  encoding is not claimed.
* The prior common RSA and named-curve EC PKCS8 key scope remains explicit.
  JCEKS serialized SecretKey entries and PKCS12 non-TLS secret/CRL bags are
  rejected rather than deserialized or silently reinterpreted as PEM. This is
  TLS identity/truststore support, not arbitrary Java KeyStore object support.
* Limits: 16 MiB store, 1024 entries/bags, 1 MiB key/cert blobs, 64-cert chains,
  8 nested safe levels, 32 attributes/bag, 128-byte salts/localKeyIds and
  1,000,000 KDF iterations. Native FFI lengths are checked. Full-MAC malformed
  structures, truncation, excessive costs/recursion and unsupported OIDs return
  errors. The synthetic smoke JCEKS corpus uses the Java-supported minimum
  10,000 iterations for practical QEMU execution; live fixtures use defaults.

OpenSSL3 legacy ciphers are fetched in a **private** LibCtx. No process/global
provider or environment setting is changed, and no TLS cipher/security policy is
relaxed. Default/native uses the installed OpenSSL backend. The bundled feature
unifies `openssl-src/legacy` into the existing vendored `no-module` build, so the
legacy store provider must be linked statically. That bundled runtime property
still requires actual acceptance, recorded separately below.

## Oracle boundaries

`NativeStoreOracle.java` independently writes and reads JCEKS and PKCS12 multiple
RSA/EC identities with different key passwords. The reader's private PKCS8 and
cert selection is compared with independently exported Java fingerprints.
The tested Sun PKCS12 provider rejects non-ASCII key/store passwords with
`Password is not ASCII`, including paired surrogates; that is recorded as
`JAVA_LIMIT`, not presented as a Java positive. Native OpenSSL-generated
Unicode/paired-surrogate PKCS12 files are successfully read by the Rust reader
and used on actual TLS paths. Java independently reads the native empty-password
file and records its actual limitation for the native Unicode file.

## Current acceptance state

| Build | Real TLS/mTLS four-path matrix | Offline corpus smoke | Status |
| --- | --- | --- | --- |
| Default/native | 6 positive combinations / 80 negative checks | 14 initialization cases / 11 strict refusals | Passed |
| Bundled with static legacy | Pending | Pending | Build/acceptance in progress; not claimed complete |

Each real positive checks admin create/describe, acknowledged produce, exact
consume and Rust protocol logger configs. Negative cases include wrong store/key
passwords, wrong alias kind/selection, mismatched passwords for another key,
untrusted client/server certificates. This adds native store format acceptance;
it does not re-count earlier frozen JKS matrices as newly executed.

Default proof logs: `/tmp/kafka-native-store-native-build.log`,
`/tmp/kafka-native-store-native-matrix.log`,
`/tmp/kafka-native-store-native-unit.log` (11 focused checks), and
`/tmp/kafka-native-store-offline-native.log`. Final all-targets/full-tree and
bundled evidence will be appended after actual verification. No local musl
build, release publication, global CI or overall compatibility report was changed.

## No-tool offline smoke for CI

```sh
bash scripts/test-keystore-offline.sh /path/to/kafka
bash scripts/test-keystore-offline.sh /path/to/arm-kafka qemu-aarch64 -L /sysroot
bash scripts/test-jks.sh /path/to/kafka --formats-only
```

The first two commands require only Bash/coreutils and the binary/optional runner,
not Java, OpenSSL command, Python, jq or a broker. The frozen encrypted synthetic
corpus includes legacy RC2/3DES, multiple aliases, empty and Unicode passwords.
`consume --max-messages 0 --timeout-ms 0` exercises actual auth conversion and C
client TLS-material initialization. It preserves zero-message semantics; it is
**not** a TLS handshake claim. Strict refusals require configuration error exit 2,
including corrupted/missing MAC and wrong/missing/certificate-only aliases.
The helper corrupts the actual stored MAC octet using its frozen offset. No
plaintext private key is written; temporary store/config files are private and
removed on exit. The third command is the independent real-broker fixture and
uses Java/OpenSSL only to generate test oracles.
