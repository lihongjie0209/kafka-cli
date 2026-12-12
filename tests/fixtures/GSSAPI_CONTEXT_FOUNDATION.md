# Owned RFC4752 context foundation

Product module commit: `fcd707c8c163c8d834bde7df795ce6493f929e65`.
This is local API/ownership/ABI evidence, **not real KDC/broker login evidence**.

Only the independent `vendor/krafka/src/auth/gssapi.rs`, root context implementation
and private FFI/module declarations were changed. AuthConfig, pool, connection,
OAuth, Cargo and static dependency sources were not edited by this worker.
`gssapi-krafka-wiring.proposed.patch` is an unapplied integration proposal for
parent coordination; `git apply --check` passed on the worker snapshot. Its
contents were not compiled by the prototype and need integration validation.

## Implemented interfaces

The independent SDK module exposes Factory/Provider/Conversation traits,
GssapiRequest, GssapiStep and six safe error categories. start returns an explicit
initial token together with the conversation. Step owns a Zeroizing token and a
final_client_response flag. confirm_broker_success is a separate operation;
is_complete remains false until the transport calls that operation after the
real final broker response. Debug does not display targets, handles or tokens.

GssapiFactoryHandle clones only the factory. new_client creates a separate lazy
OnceLock/provider cell; GssapiClientHandle clones share that one client's cell.
Factory creation remains fast/no KDC; provider failures are cached categories.
The parent pool integration must fork once per pool/client, then share its
client handle among connection configurations.

Root `context::Conversation::start(executor, session, service, hostname, deadline,
cancel)` returns (Conversation, Step). Context/LayerOffer/AwaitBroker are separate
states. MIT does all init/unwrap/wrap; only COMPLETE/CONTINUE_NEEDED are accepted
for init, exact COMPLETE for unwrap/wrap, Kerberos mech and MUTUAL/INTEG flags
are required at context completion. The authenticated offer uses the existing
four-byte no-layer codec; empty authorization identity is selected, default QOP
and no confidentiality are used for the selection wrapper.

Executor bounds: 1..4 workers, queue0..16, live contexts1..64. Each job owns its
entire C context, request and credential lease; the async runtime never operates
on an in-flight C context. A separate cleanup channel is logically bounded by
the live-context permits and is drained by the same workers. A conversation or
late receiver can be dropped with a full ordinary queue without creating a new
thread or freeing a concurrently executing context. Its permit is released only
after C deletion and remaining owned fields are destroyed.

The same absolute deadline/cancellation flag governs all steps. Caller expiry
does not interrupt MIT C. Running jobs remain occupied until C returns and late
results clean up on workers. No hard-cancel, all-token-copy erasure, network login
or KDC-free Cyrus IO claim is made. Existing Kafka send codec copies tokens to
ordinary protocol Vec buffers; the local Zeroizing owner does not erase those
other copies. Parent retains frame/round bounds and actual broker success checks.

## Exact local checks

An independent temporary Cargo prototype at
`/tmp/controller-gss-context-prototype` includes the two real module source paths
directly, without copying product files or claiming an unexported ordinary root
Cargo check covered them. Dependencies: tokio1.53.1 (sync/macros/rt/time),
zeroize1.9.0; the small prototype lock is outside the repository. Root lock and
Cargo were not changed.

Rust1.88 actual test command:

```
KAFKA_GSS_ABI_LAYOUT='buffer=16/8 oid=16/8 oidset=16/8 pair=16/8 store=16/8' \
CARGO_TARGET_DIR=/root/code/kafka-cli-controller/target/msrv188-jmx \
CARGO_BUILD_JOBS=2 \
RUSTFLAGS='-L native=<offline-MIT-prototype-lib> -l static=gssapi_krb5 -l static=krb5 -l static=k5crypto -l static=com_err -l static=krb5support -l resolv -l dl -l pthread' \
cargo +1.88.0 test --locked --offline \
  --manifest-path /tmp/controller-gss-context-prototype/Cargo.toml -- --nocapture
```

**16 passed,0 failed,0 ignored**, 0.11s. Log:
`/tmp/controller-gssapi-context188.log`. Nine foundation cases plus two independent
SDK contract cases and five executor/confirmation/cleanup cases. Null-credential/
context sentinels in ownership tests are explicitly test-only, not authentication.
Real MIT local cache/name tests remain included.

Frozen test ELF:
`/root/code/kafka-cli-controller/target/msrv188-jmx/debug/deps/controller_gss_context_prototype-ba971bdd1b1dd389`
SHA256 `40970f98044f81f089cd775d91f0356579af359228126f04f8b00a000ff01c4c`.
ldd shows libc/libresolv/libgcc only, no dynamic libgssapi/libkrb5 instance.

The extended C ABI probe compiled with the same offline1.22.3 headers and static
archives, `-Wall -Wextra -Werror`, checking init/wrap/unwrap/delete as well as
acquire/inquire prototypes. Output matches all five Rust size/offset pairs16/8.
ELF `/tmp/controller-gssapi-context-abi`, SHA256
`4c94c9237cb31af2ef219aed4f23dd8e9712bfadf9821c46e4955de396a117b0`.

Rust1.96 prototype all-targets Clippy passed with all/pedantic/nursery and
`-D warnings`, using the project's missing-errors/panics-doc exceptions. No lint
allow was added. rustfmt and git diff --check passed. This is not a final locked
root Cargo1.88 closure or musl/architecture certificate.

No KDC/Kafka process was started during these tests. Test-owned MEMORY caches
and bounded jobs/contexts were released; frozen evidence remains on disk. The
same-source KDC fixture and parent SDK/protocol routing still need an actual
frozen-binary acceptance run before login can be marked passed.
