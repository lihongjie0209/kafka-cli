# Local rust-rdkafka configuration security patch

Baseline: crates.io rdkafka 0.39.0, MIT. Archive SHA-256:
`d7956f9ac12b5712e50372d9749a3102f4810a8d42481c5eae3748d36d585bcf`.
Upstream LICENSE, README, original manifest and all library source are retained.
External examples/tests/benches/tooling are omitted and their target declarations
removed from the normalized manifest; upstream dev-dependencies remain for
embedded library unit tests. Additional OAuth changes are described below.
The retained original manifest is excluded from packaging under its reserved
Cargo.toml.orig name; Cargo generates the package's own original manifest.

Functional delta (`config-security.patch`): include `ssl.key.pem` in private
Debug/error/cleanup detection; redact both value and diagnostic text on sensitive native
configuration-set errors; zeroize sensitive Rust configuration strings when
ClientConfig drops. The manifest adds only zeroize 1.8 (already in the root
dependency graph). The existing zeroize crate supplies memory erasure rather
than a local unsafe wiping implementation.

The final configuration audit extends private detection to password/secret
suffixes and OAuth config strings without changing public config_map semantics.
set/remove/extend clear displaced owned secret values, not only the values left
at Drop; extend remains last-value-wins. FFI scratch bytes are zeroized after
CString conversion on both native setter success and failure. NUL conversion
keeps its upstream error variant/payload and masked Debug/Display; this is not
a claim that every caller-owned error payload or third-party copy is erased.

Public constructors, signatures, Clone, set/get/remove/extend/from-iterator and
native creation behavior remain unchanged. Debug is sanitized. `get` returns
the configured value. `config_map` preserves upstream's existing behavior:
password fields are replaced by its existing placeholder, **ssl.key.pem remains
raw**. Do not log that returned BTreeMap or the raw get result. The CLI never
uses either accessor for logging. Public certificates remain visible in Debug,
private-key PEM does not. The existing NUL
error type and its already-masked Debug/Display are preserved. Native errors
retain the ClientConfig variant and native result code; only sensitive textual
payloads are redacted. ClientConfig does not implement Copy and retains Clone.

Reproduce the baseline contrast with
`bash scripts/audit-native-config-secrets.sh`. It builds unmodified crates.io
0.39.0 and this patch against the same local native SDK in an isolated target.
It reports disclosure booleans, never synthetic secret contents. Upstream leaks
ssl.key.pem via Debug and a Java store-password value via the native setter
error. Patched Debug/error output is false for each. Raw PEM in config_map is
true in both, an intentional public accessor boundary rather than a claim of
complete secrecy. NUL errors are safe in both.
`tests/config_secret_redaction.rs` additionally covers store/key/SASL passwords,
token-HMAC markers, native errors, private key vs public certificate distinction,
and existing config construction/cloning APIs. The vendor unit test directly
exercises the cleanup routine invoked by Drop on live strings, including keys,
passwords and a separate clone, while preserving public certificate contents.
Tests do not read freed allocations, which would be undefined
behavior rather than valid erasure evidence.

Upgrade: fetch and verify a new upstream archive; compare its config redaction,
native error construction and Drop behavior first. Reapply only missing fixes
and the zeroize dependency; regenerate this functional patch. Preserve all
licenses and library source, remove only omitted target declarations. Run the
comparison script, root redaction/unit/clippy checks, native/bundled JKS and
ordinary PEM/token regressions. Check `cargo package --allow-dirty --no-verify`
against this manifest so trimming does not leave missing targets/assets.
Also run `cargo package --allow-dirty --features ssl` to build-verify the
generated archive. The earlier security-only verification included LICENSE and
all retained library source; it predates the OAuth delta.
Once upstream covers these fixes, remove this patch and the root Cargo override.
# Java JAAS diagnostic guard

Secret-key classification uses ASCII case normalization without changing the
actual property keys. This covers `sasl.jaas.config`, password/secret suffixes,
`ssl.key.pem` and OAuth configuration, including invalid uppercase spellings,
for Debug, setter errors and owned-value cleanup. Explicit
`get` and upstream-compatible `config_map` data access stay unchanged. The CLI
rejects this Java-only login-module setting before native construction, without
parsing or echoing its value. Reapply this one-key classification when upgrading
the SDK; `tests/jaas_secret_rejection.rs` checks real CLI and SDK diagnostics with
new synthetic sentinels, including explicit-access compatibility.

OAuth integration also classifies bearer-token strings, issuer private-key PEM,
assertion private-key PEM/passphrases and token-endpoint URLs (which may contain
credential query parameters). Classification is ASCII case-insensitive, public
certificate PEM remains public, and explicit get/config_map values retain their
previous semantics. Neither this SDK nor the CLI claims control of caller-made
copies obtained through explicit accessors.

# Configured OAuth refresh provider

## DescribeConfigs resource errors

The upstream DescribeConfigs future discarded each ConfigResource error and
returned an empty successful resource on authorization rejection. Check the
native resource error before decoding entries and preserve it in the existing
ConfigResourceResult::Err variant. Public signatures and successful rows stay
unchanged. This was independently observed with a real Kafka4.4 GSS identity:
Java ConfigCommand rejected DESCRIBE_CONFIGS, the authorizer recorded the same
denial, and the unpatched native CLI printed an empty successful table. The
existing CLI already propagates per-resource Err values; no command exit-code
policy change is needed. Real fixed-binary acceptance is tracked separately.

## Explicit GSS credential lease API (integration in progress)

The additive `gssapi` module defines a per-client factory, bounded acquisition
request and owning native-credential lease. Its unsafe constructor requires a
credential from the exact GSS library linked to Cyrus and a thread-safe owner
that pins the generation. The native callback-specific metadata does not
replace general ClientContext opaque data. Native SASL disposal precedes lease
release; configurations duplicate provider state with independent cancellation.
Explicit provider mode does not fall back to an external kinit command or
default credentials when its state is cleared, filtered or unavailable.

Provider errors are erased and replaced by static authentication diagnostics.
External providers remain responsible for avoiding secret-bearing prints and
panic hooks. Acquisition deadlines bound waiting, not arbitrary blocking native
GSS calls. Root KDC authentication, optional static build and cross-architecture
acceptance remain separate checks; API/ownership tests are not login evidence.

The additive `oauth` module supplies a provider independent of ClientContext.
The general native opaque pointer retains its existing meaning. Each native
client owns an independent cancellation state; native configuration duplication
clones an owned reference through dedicated clone/destroy hooks. Native destroy
finishes before the Rust provider reference is released. Failed native creation
destroys the still-caller-owned configuration instead of leaking it. Public
get/config_map semantics are unchanged; returned values are caller-owned data.

Providers execute on the native SASL background queue, including Admin clients
without application polling. Tokens and temporary FFI buffers owned here are
zeroized. This does not promise erasure of opaque third-party copies. External
providers may print or panic: catch_unwind cannot suppress their panic hook, so
their diagnostics remain the caller's responsibility. Built-in providers must
return sanitized errors rather than panic on input.

On upgrade compare native configuration ownership, background SASL callback
support and callback clone/drop ordering before reapplying this delta. Run
`tests/oauth_provider_sdk.rs` in both build modes; it exercises real C callback,
configuration duplication, failed creation and concurrent destroy behavior.
