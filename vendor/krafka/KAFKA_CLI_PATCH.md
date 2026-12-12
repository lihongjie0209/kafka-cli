# Local krafka patch

Source: crates.io krafka 0.14.0 (https://github.com/hupe1980/krafka).
Published crate SHA256: 94d846c60462b2292fc648a3605cc179c7634d8805f60624a5e2486069c54213.
Original MIT / Apache-2.0 licenses retained. All library source is preserved;
unrelated examples, tests, benches, docs and crate tooling are omitted, and
their target declarations are removed from the normalized Cargo.toml.

Auth delta: AuthConfig::with_tls(TlsConfig) in src/auth/mod.rs.
This consuming builder sets SSL / SASL_SSL and stores the
caller's CA and optional client certificate. Existing authentication,
certificate verification, timeouts and connection pooling remain upstream code.
The CLI uses it for SCRAM-SHA-256/512 over TLS rather than process environment
mutation. Kafka lacks SCRAM-PLUS, so the CLI explicitly disables the upstream
SCRAM channel-binding extension while retaining TLS certificate verification.

JKS TLS material delta: additive TlsConfig::with_ca_cert_der and
with_client_cert_der accept owned in-memory certificate DER and PKCS#8 key DER.
Existing file builders keep their signatures and clear the corresponding memory
override; the last setter wins. An Arc stores optional memory material without
inflating authentication futures. Private-key buffers use upstream zeroize and
are excluded from TlsConfig Debug. TLS root/client loaders consume memory without
opening files; certificate verification and client key matching remain rustls.
An explicit memory CA uses pinning unless native roots were explicitly selected.
Upgrade by comparing these two auth source files with the baseline; drop this
delta if upstream gains an equivalent memory API, retaining PEM/JKS TLS/mTLS
tests and Debug redaction checks.

Final TLS audit: a PEM certificate loader returning zero certificates is now a
configuration error, including empty files and non-PEM binary containers. This
prevents explicit CA paths from silently leaving an existing root store usable.
The CLI separately pins explicitly selected PEM CAs; an SDK caller's explicit
with_native_roots additive choice is preserved. Existing file APIs/signatures
and internal JKS in-memory DER builders remain unchanged.

Delegation-token delta: AuthConfig::with_scram_token_auth and
ScramClient::with_token_auth append tokenauth=true to client-first-message-bare.
The existing SCRAM proof calculation signs the full message including this
extension. SASL authenticator construction passes the flag for SHA-256/512;
default password authentication remains false. Token ID/HMAC use the existing
redacted username/password credential types. No environment workaround is used.
The token-only upstream delta is recorded in delegation-token.patch.

Share delta (all in src/share_consumer/mod.rs):

- Clamp the connection timeout to the request timeout so a bounded request below
  ten seconds can construct a consumer.
- Serialize network ShareFetch and ShareAcknowledge session epoch use. Buffered
  records and heartbeats continue independently, and fetches across brokers in
  the same round retain upstream concurrency.
- Protect asynchronously drained acknowledgements with the existing
  PendingAckGuard, so aborting a task requeues its outstanding acknowledgements.
- Return permanent topic/group/cluster authorization errors from poll instead
  of treating them as empty fetches and retrying forever.
- Expose commit_sync_with_results / commit_async_with_results and a separate
  ShareCommitResultsHandle. Preserve the original public ShareCommitHandle and
  unit-result commit API. Preserve per-topic/partition/requested-range results
  across brokers; classify each partition response before restoring only failed
  ranges. Existing unit-result commit methods retain their aggregate error API.
  Successful top-level responses consume the session epoch even when individual
  partitions fail. Do not retry a confirmed partition after another one fails.
  Broker responses contain partition status only; requested offset ranges are
  mapped from the original request and are not per-offset wire results.

Upgrade procedure: replace with a new upstream crate, reapply only missing
fixes, run scripts/test-auth.sh, scripts/test-share-completion.py and
scripts/test-share-partial.py. Remove
individual deltas when upstream supplies equivalent APIs or fixes. Do not edit
the Cargo registry cache. No runtime environment mutation is used.

Share performance configuration delta (independent of acknowledgement completion):
`ShareConsumerBuilder::fetch_max_bytes` forwards a validated positive value to
the existing ShareFetch MaxBytes field. `recv_buffer_size` forwards a positive
u32-bounded size to the existing ConnectionConfig TCP receive-buffer setting;
the existing socket constructor applies SO_RCVBUF. Default SDK behavior remains
50 MiB fetch and OS-default receive buffer when these setters are unused.

Optional native TLS delta: `openssl-tls` adds `TlsConfig::with_native_openssl`
and an additive, feature-gated `MaybeSecureStream::OpenSsl` variant. Existing
public rustls connector/configuration functions and default behavior remain.
The additive public `auth::tls::{TransportConnector, build_transport_connector,
connect_transport}` API permits other protocol clients to share this selection;
the latter returns `MaybeSecureStream` (AsyncRead + AsyncWrite + Unpin + Send).
The public connector type and both backend variants have API documentation;
upgrades must retain the upstream missing-docs check for these additions.
`TlsConfig::with_native_cipher_list` additionally maps an explicit OpenSSL
TLS <=1.2 cipher list, matching librdkafka's existing `ssl.cipher.suites` option.
No list is added when omitted; no security-level, provider or process-environment
setting is changed. In particular DSA server acceptance uses explicit DHE-DSS
AES-GCM suites, rather than widening DEFAULT or enabling legacy TLS ciphers.
The internal cached connector and transport dispatch use the same entry points. The native
connector requires certificate/hostname verification and TLS 1.2 or newer,
replaces default roots when explicit roots are supplied, and accepts client
identity DER in memory. It never changes the environment or global providers.
The existing connection deadline, refresh cache and SASL handshake are reused.
`tokio-openssl` 0.6.5 is MIT/Apache-2.0 and wraps the existing OpenSSL dependency;
no helper executable or additional crypto library is introduced. Upgrades must
recheck original public API compatibility, hostname/CA rejection, handshake
timeouts, PEM/store four-path fixtures, and feature-disabled compilation before
removing/reapplying this delta. Upstream LICENSE-MIT/LICENSE-APACHE are retained.

## OAuth refresh scheduling

`src/auth/oauthbearer.rs` adds a cache-change Notify. The proactive task registers
its waiter before reading the cache, so an initial token fetch or concurrent
cache replacement wakes and recalculates the original timer. Unknown-expiry
entries use the remaining maximum cache age. A one-second minimum prevents a
valid token shorter than the 30-second skew window from causing a busy loop.
Demand refresh still checks staleness immediately. Tasks sharing a handle
recheck freshness after acquiring the refresh mutex instead of duplicating HTTP
requests. Cache read/write guards are not held across the provider await.

The public provider/handle/getter APIs, existing cache and error semantics are
retained. Aborting the returned JoinHandle drops its waiter and in-flight future
and releases refresh serialization. Root blocking HTTP adapters separately own
their inputs through cancellation and native cleanup; this does not promise
immediate cancellation of arbitrary third-party blocking provider code.

`tests/oauth_refresh_sdk.rs` uses real-clock, bounded public-API tests. The pinned
implementation reproduces two failures (initial wake and short-token busy loop),
while timer/in-flight/pool cancellation and refusal of stale credentials are retained
as independent regression cases. Re-run these tests in both builds on upgrade;
do not substitute the static/client-secret broker matrix for refresh evidence.
