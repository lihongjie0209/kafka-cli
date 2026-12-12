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
