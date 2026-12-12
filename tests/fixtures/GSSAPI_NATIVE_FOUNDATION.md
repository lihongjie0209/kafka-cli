# GSSAPI native credential foundation (2026-12-12)

Product foundation: `df37a1852f792b26e0badbff2c171bb546f983be`.
This is an intermediate local API/ABI milestone, **not completed broker/KDC
authentication, renewal, SDK/Cyrus integration, or cross-target delivery**.

## Ownership and API boundary

Controller worker owns only `src/gssapi.rs`, its private `gssapi/ffi.rs`, this
audit and `gssapi_abi.c`. Parent owns the SDK factory/provider/connection lease
and C glue; offline owns static MIT/Cyrus sources, Cargo and license delivery.
No root module export, Cargo or vendor change is included in the foundation.

* `AcquireRequest::new(principal, Source::{Keytab,Cache})` validates explicit
  input. Cache names require FILE:/MEMORY:, never implicit default lookup.
* `Acquirer::new(workers, queued)` limits workers to 1..=4 and queued jobs to
  0..=16. The parent factory should share one bounded pool across lazy clients;
  creating a new pool per request would defeat the process resource bound.
* `Session::new(template, Arc<Acquirer>)` does not contact a KDC. Each client
  (including an SDK configuration duplicate) receives a new Session. Sessions
  share only the worker pool, not MEMORY caches or credential generations.
* `Session::acquire(service, hostname, deadline, cancellation)` gets/reuses a
  generation and prewarms the target inside a worker, then returns a `Lease`.
* `Lease::as_raw()` is the borrowed **gss_cred_id_t itself**, never its address.
  Parent can pass `Arc<Lease>` as the owner of its unsafe SDK lease constructor.
  The connection must retain this owner through `sasl_dispose`/context deletion.
  There is no raw-pointer registry or dynamically loaded GSS wrapper.

Each generation owns a fresh MIT MEMORY cache, credential and acquisition
lifetime. FILE inputs are copied with `krb5_cc_copy_creds` before GSS use. Only
the owned destination is initialized/destroyed. GSS acquires INITIATE credentials
with the explicit Kerberos principal name type and a one-element Kerberos mech
set. Acquired principal equality is checked with `gss_compare_name`.

MIT's `acquire_init_cred` resolves its default client keytab even when ccache is
explicit if `client_keytab` was omitted. Cache-only mode therefore pins an empty
private MEMORY keytab, preventing ambient keytab fallback on ticket expiry.
Keytab mode explicitly selects `client_keytab`, not acceptor `keytab`.

Old generations remain alive through outstanding leases when a session replaces
its cache generation. Reacquisition is not a promise that arbitrary ccache TGTs
can be renewed: renewable flags and KDC policy still govern ticket renewal.

## Blocking and protocol limits

MIT acquire/init calls may block for DNS/KDC IO. The deadline bounds caller
waiting; cancellation skips queued work or discards a late result. It does not
interrupt a running C call. Running workers retain request storage and owners
until C returns; exhausted workers/queue reject submissions with `Busy` rather
than spawning replacements. Dropping the pool detaches existing workers rather
than joining blocked C code. These threads may remain until C returns, possibly
for an implementation-dependent duration. No pthread cancellation is attempted.

Target prewarming imports service@hostname and performs the first MIT
`gss_init_sec_context` step, retaining its cached service ticket and deleting the
temporary context/output. COMPLETE or CONTINUE_NEEDED is accepted for this
preparation only; no server response/authentication success is fabricated.
Cyrus still establishes its own context. Expiry/referrals/policy/cache eviction
can still make Cyrus contact a KDC on its IO thread; prewarming does not remove
this remaining blocking boundary.

RFC4752 support here is the bounded plaintext no-security-layer negotiation
codec. It requires the caller to pass authenticated GSS_Unwrap output with exact
GSS_S_COMPLETE; MIT must perform unwrap/wrap and all cryptography. The codec
rejects truncation, trailing bytes, unknown layer bits, integrity/privacy-only
offers and nonzero server buffer when no security layer is advertised. Client
selection is 01 00 00 00 plus UTF-8 authzid (no terminating NUL). Any SASLprep
preparation required for nonempty authzid remains the integrating caller's duty.

## Actual local evidence

Offline supplied prototype paths (same MIT static instance, not copied here):

```
/root/code/kafka-cli-offline/target/native-completion-offline/debug/build/krb5-src-8fe7f33cdd864303/out/install/include
/root/code/kafka-cli-offline/target/native-completion-offline/debug/build/krb5-src-8fe7f33cdd864303/out/install/lib
```

Static link order: gssapi_krb5, krb5, k5crypto, com_err, krb5support; then
resolv, dl, pthread. This supplied prototype was built by offline with Rust1.96;
the tests below compile the standalone Rust module with **Rust1.88** against it.
This is not proof of the eventual locked Cargo closure's Rust1.88 build.

`tests/fixtures/gssapi_abi.c` compiled with `cc -Wall -Wextra -Werror`, the
prototype include/lib paths, static MIT linkage and the order above. Its function
pointer assignments check acquire/inquire signatures. Layout output:

```
buffer=16/8 oid=16/8 oidset=16/8 pair=16/8 store=16/8
```

The identical layout string was passed as compile-time `KAFKA_GSS_ABI_LAYOUT` to:

```
rustc +1.88.0 --edition 2024 --test src/gssapi.rs \
  -L native=<prototype-lib> \
  -l static=gssapi_krb5 -l static=krb5 -l static=k5crypto \
  -l static=com_err -l static=krb5support -l resolv -l dl -l pthread \
  -o /tmp/controller-gssapi-pure-tests
/tmp/controller-gssapi-pure-tests --nocapture
```

**9 passed, 0 failed, 0 ignored**, 0.10s. Log:
`/tmp/controller-gssapi-mit1223-local.log`.

Coverage: exact C/Rust layout match; real MIT MEMORY uniqueness/destruction;
missing FILE source stays absent and errors redact source/principal; empty
cache/keytab reject credentials; actual principal import/compare/release;
generation lease retention (null-credential test sentinel, not authentication);
RFC4752 malformed/valid frames; explicit input validation; caller cancellation
versus deadline; blocked simulated backend retains its input after caller
timeout, full queue rejects work, cancelled queued job never executes, and pool
drop does not join the blocked worker.

Standalone `clippy-driver`1.96 lib/test metadata checks passed with all,
pedantic and nursery plus `-D warnings` (same missing-errors/panics-doc exceptions
as project policy). rustfmt1.96 and git diff --check passed. No allow was added.
These are explicitly standalone checks, not ordinary Cargo checks of an
unexported root module.

Frozen ELF SHA256:

* Rust test: `4b4c1afa4b248d49b67934382c47ff116040e97b16167d561911c3d6aa36fbf0`
* C ABI probe: `a3745e7484031fb0ae304745d005c6b838d77ce637fb905542c39f974bf3260e`

No KDC/broker started, no env written, no kinit/helper launched, no musl/release
build and no remote change. Owned MEMORY resources and test worker threads were
released; the FILE negative test created no file. Frozen binaries/log stay /tmp.

## Next integration evidence required

Parent/offline final same-instance static build and SDK lease glue; real owned
KDC with keytab login, principal mismatch and expiry failures, copied FILE bytes
unchanged, two simultaneous clients/principals isolated, generation replacement
with active old leases, real service prewarm and broker SASL authentication;
cancel/deadline with a slow KDC while documenting third-party blocking lifetime.
Musl x86_64/aarch64, locked Rust1.88 closure and complete embedded C licenses
remain offline/parent delivery checks, not certified by this local milestone.

## Source anchors

* MIT1.22.3 [gssapi_ext.h](https://github.com/krb5/krb5/blob/krb5-1.22.3-final/src/lib/gssapi/generic/gssapi_ext.h): credential-store ABI.
* MIT1.22.3 [acquire_cred.c](https://github.com/krb5/krb5/blob/krb5-1.22.3-final/src/lib/gssapi/krb5/acquire_cred.c): explicit cache/default client-keytab and refresh paths.
* MIT1.22.3 [kt_memory.c](https://github.com/krb5/krb5/blob/krb5-1.22.3-final/src/lib/krb5/keytab/kt_memory.c): separate MEMORY keytab backend.
* [RFC4752 section3.1](https://www.rfc-editor.org/rfc/rfc4752.html#section-3.1): client negotiation and authenticated four-octet server offer.
* Fixed sasl2-sys [common.c](https://github.com/MaterializeInc/rust-sasl/blob/f0a3c3050256c4ed35dec29e22e8547738fa7f4b/sasl2-sys/sasl2/lib/common.c): SASL_GSS_CREDS stores value itself; application owns handle.
