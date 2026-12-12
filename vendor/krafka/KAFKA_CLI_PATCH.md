# Local krafka patch

Source: crates.io krafka 0.14.0 (https://github.com/hupe1980/krafka).
Published crate SHA256: 94d846c60462b2292fc648a3605cc179c7634d8805f60624a5e2486069c54213.
Original MIT / Apache-2.0 licenses retained. All library source is preserved;
unrelated examples, tests, benches, docs and crate tooling are omitted, and
their target declarations are removed from the normalized Cargo.toml.

Only functional upstream delta: AuthConfig::with_tls(TlsConfig) in
src/auth/mod.rs. This consuming builder sets SSL / SASL_SSL and stores the
caller's CA and optional client certificate. Existing authentication,
certificate verification, timeouts and connection pooling remain upstream code.
The CLI uses it for SCRAM-SHA-256/512 over TLS rather than process environment
mutation. Kafka lacks SCRAM-PLUS, so the CLI explicitly disables the upstream
SCRAM channel-binding extension while retaining TLS certificate verification.

Upgrade procedure: replace with a new upstream crate, reapply the single builder
if still needed, run scripts/test-auth.sh, and remove this patch when an
upstream public API accepts TLS configuration for SCRAM. Do not edit the Cargo
registry cache. No runtime environment mutation is used.
