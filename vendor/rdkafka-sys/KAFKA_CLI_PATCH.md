# Local librdkafka SCRAM delegation-token patch

Source: crates.io rdkafka-sys 4.10.0+2.12.1, crate SHA256
e234cf318915c1059d4921ef7f75616b5219b10b46e9f3a511a15eb4b56a3f77.
Rust bindings: https://github.com/fede1024/rust-rdkafka (MIT).
librdkafka 2.12.1: https://github.com/confluentinc/librdkafka (BSD-2-Clause).
Original notices and bundled component licenses are preserved. Only source and
required native build assets are imported; unrelated tests/examples/distribution
packaging and documentation diagrams are omitted.
Vendor-local Git attributes preserve upstream source/license whitespace and
unified-patch context rather than reformatting upstream text for diff checks.

Functional delta: three files in librdkafka/src. rdkafka_conf.h stores an immutable
boolean, rdkafka_conf.c exposes the default-false sasl.token.auth property, and
rdkafka_sasl_scram.c appends tokenauth=true to client-first-message-bare when set.
The existing SCRAM transcript/proof calculation automatically signs this extension.
Default password login and public C/Rust API signatures remain unchanged.
The root dependency pins the 4.10.0 base version so a routine Cargo update cannot
silently select a newer unpatched native SDK. The exact three-file functional
delta is recorded in tokenauth.patch for review and reapplication.

Username/password contain the token ID and base64 HMAC. No environment mutation,
Java bridge, plugin, proxy or external runtime helper is used by the Rust CLI.
TLS verification and zeroization/redaction of existing credential fields remain
upstream behavior. Native OpenSSL/CMake/Make build assets are build-time inputs.

Upgrade: replace with the next official rdkafka-sys crate, reapply only missing
tokenauth support, preserve all license files, and rerun token/auth/mTLS matrices
for both default and bundled builds. Remove this patch when upstream exposes an
equivalent SCRAM extension. Never edit the global Cargo registry source cache.

## Dedicated OAuth callback ownership

Additive C entry points attach an OAuth-only opaque pointer, optionally with
clone/destroy hooks. The existing general opaque pointer and callback fallback
remain compatible. Configuration duplication invokes the ownership hook;
filtered duplication clears the associated callback if its dedicated state was
excluded. The Rust bindings expose these functions without changing old APIs.
Token strings owned by the OAuth native state are cleared on replacement and
destruction; this is not a claim about every native protocol buffer or copy.

The Make build refreshes its OUT_DIR source copy on each relevant source change
and declares the vendored native directory as a rebuild input. This prevents an
incremental build from linking stale native code after a local source patch.
The CMake build continues to consume the same vendored source directly. No
system library installation or process environment mutation is required.

Upgrade: compare upstream dedicated opaque ownership and conf_dup behavior,
reapply only missing API/cleanup changes, regenerate bindings, and run the real
SDK lifecycle tests in default and bundled builds. Retain the MIT binding and
BSD-2-Clause native licenses and all bundled dependency notices.
