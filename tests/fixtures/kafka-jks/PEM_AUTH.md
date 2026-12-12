# Shared inline and encrypted PEM authentication

The application validates inline PEM and encrypted PEM file identities with
bounded native OpenSSL parsing, checks the leaf public key against the private
key, and supplies memory DER to the Rust protocol transport. No helper, password
prompt, environment change or decrypted private-key file is used. Owned PEM/DER
copies are zeroized. Native C public getters retain the original configuration
values; Debug redacts secrets. External borrowed values/getter copies remain
the caller's responsibility.

The optional krafka `openssl-tls` feature reuses the existing OpenSSL backend.
Each connector owns its SSL context. This does not enable global/legacy TLS
providers, weaken cipher policy or disable verification. Peer and hostname
verification are mandatory, TLS 1.2 is the minimum, and explicit CA material
replaces the system root store. Existing public rustls APIs/default selection
remain compatible. The application selects native TLS for converted identities;
ordinary unencrypted PEM file paths retain their prior path until the separate
N15 conversion/algorithm acceptance work.

## Frozen network evidence

Run `bash scripts/test-jks.sh BINARY --pem-only`. Each build passed four positive
combinations (RSA/EC, inline/location, encrypted AES256 PEM) through admin,
acknowledged produce, exact consume and Rust protocol configs. All 32 negatives
passed: wrong password, untrusted server/client and hostname mismatch, each
configuration style and all four paths. Errors are scanned for fixture secrets.

Both builds also passed the native-store regression (6 positive combinations,
80 negatives), offline corpus (14 initialization cases, 11 refusals), and the
bundled binary passed the isolated-filesystem proof without shared libcrypto,
libssl, legacy.so, Java or an OpenSSL executable.

* Native artifact `/tmp/kafka-native-pem-native-frozen`, SHA256
  `9eb578bfc57e14486ab4fcfd82698a4f6d7fce31a778f87b80d187c3e769a132`.
* Bundled artifact `/tmp/kafka-native-pem-bundled-frozen`, SHA256
  `bd60a46994918efc6bd2c9d40f88d769f99615fd364d190edd8d7d024216880b`.
* Frozen fixture SHA256
  `48b5b11dd5d391d756ba9848c647eab5665a4a19e7bf65c6d04eceb57dbda047`.
* Logs `/tmp/kafka-native-pem-{native,bundled}-matrix.log`,
  `/tmp/kafka-native-pem-{native,bundled}-stores-regression.log`,
  `/tmp/kafka-native-pem-offline-{native,bundled}.log`,
  `/tmp/kafka-native-pem-hermetic.log`.

Artifacts freeze the implemented product behavior before subsequent test,
import placement, formatting, documentation and additive API visibility edits;
those edits do not change handshake behavior. Both full lib runs passed
438 tests with 2 ignored. Strict lib/bin Clippy passed for both builds;
all-targets Clippy is explicitly not claimed: the independently owned
`java_pattern` Java oracle had `too_many_lines` and `option_if_let_else` findings.
Logs use `/tmp/kafka-native-pem-*`; the final additive API contract has its own
`/tmp/kafka-native-pem-public-api.log`.

## Additive transport API for other protocol clients

Module `krafka::auth::tls` exposes:

```rust,ignore
pub async fn build_transport_connector(config: &TlsConfig) -> Result<TransportConnector>;
pub async fn connect_transport(
    stream: tokio::net::TcpStream,
    hostname: &str,
    sni_hostname: Option<&str>,
    connector: &TransportConnector,
) -> Result<MaybeSecureStream>;
```

The stream implements AsyncRead + AsyncWrite + Unpin + Send; callers retain
their handshake deadline. `TlsConfig::with_native_openssl` is gated by
`openssl-tls`. JMX can consume `protocol_auth`'s existing TLS selection rather
than inventing a separate selector or duplicating conversion. Original public
`build_tls_connector` / `connect_tls` signatures remain unchanged.

`tokio-openssl` 0.6.5 adds one lockfile package, licensed MIT/Apache-2.0, and
depends on existing OpenSSL and Tokio versions. It declares no higher MSRV;
OpenSSL 0.10.82 declares Rust 1.80 and the locked Tokio declares 1.71. Final
integrated Rust 1.88 compilation remains the parent delivery check. No local
musl build or publication was performed. Ed25519/Ed448/RSA-PSS and attributes
have native PKCS8 unit coverage; their server/TLS acceptance is separate N15
work, not implied by the RSA/EC network results here.
