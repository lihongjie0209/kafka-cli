# Native GSSAPI: next bounded integration (pending real login)

Historical interface proposal below: the independent modules are now implemented
in fcd707c; see GSSAPI_CONTEXT_FOUNDATION.md for authoritative APIs/local evidence.
Network/SDK integration and real login are still separate acceptance gates.

The foundation's standalone9 tests prove local API/ABI behavior only. This file
and `verify_gssapi_native.py` prepare the next independent real KDC/Kafka stage.
No SDK/auth/Cargo file is changed by these fixture assets.

## Supplied runtime fixture

```
python3 tests/fixtures/verify_gssapi_native.py \
  --binary /absolute/path/to/frozen/kafka \
  --kafka-home /root/code/kafka-cli/.kafka/kafka_2.13-4.4.0 \
  --mit-prefix /absolute/path/to/signed-1.22.3-test-tools
```

Offline supplies test krb5kdc/kdb5_util/kadmin.local from the SAME verified MIT
1.22.3 source. No second MIT distribution/download or build is performed by this
script. A prefix can contain tools under bin or sbin. `--prepare-only` writes
assets without starting processes or proving login; its summary explicitly says
prepared and login_verified=false. It does not require the tools to exist yet.

Normal mode creates a private700 evidence directory, private configs/keytabs,
dynamic loopback ports, a stashed dedicated realm/database, two random-key client
principals and kafka/localhost. Test-only Java starts an owned Kafka4.4 broker
with bounded384MiB heap/two CPUs; the product never launches Java or kinit.
Official Java TopicCommand is an independent oracle with its own valid JAAS
file for the same identity. Native properties use only principal/keytab/service
and empty kinit.cmd, as confirmed by parent. No JAAS is fed to the Rust CLI.

The fixture child env supplies its private KRB5_CONFIG and KDC profile. It removes
credential selectors KRB5CCNAME/KRB5_CLIENT_KTNAME/KRB5_KTNAME and trace overrides.
This proves no product environment writes/credential selector dependence; it
does NOT claim MIT ignores process realm configuration. Product may read an
existing KRB5_CONFIG. The parent environment is never mutated.

Planned assertions (not yet executed):

| Case | Required evidence |
| --- | --- |
| alice native/Java keytab login | actual topic partition0, leader1, replicas/ISR[1]; native JSON envelope has no errors |
| wrong keytab for principal | native nonzero, no fallback to a different identity |
| wrong service principal | native nonzero, real service-ticket/auth failure |
| nonempty kinit.cmd | native rejects; fixture command is never executed |
| bob valid keytab, no topic ACL | native/Java nonzero with authorization category, distinguished from failed authentication |
| alice after failures | successful exact partition readback, original keytab digest unchanged |
| final administrator readback | topic still present after negative reads |
| cleanup | only owned process groups TERM then bounded wait; any forced kill is recorded explicitly |

The initial matrix uses one realm/version/listener and no arbitrary failure
tasks. FILE-copy/concurrent-client generation replacement/expiry/slow KDC and
direct krafka wire login are subsequent explicit evidence gaps until respective
interfaces are wired; this asset does not imply those tests passed. Parent's
rdkafka SDK/C glue is still required before even the initial native login can run.

## krafka additive interface proposal

Do not put GSS handles in AuthConfig Debug/opaque credential strings. Add a
separate new GSS module with object-safe interfaces; AuthConfig/secure.rs get only
narrow optional provider/state fields later, coordinated with the OAuth owner.
The public interfaces should carry opaque Rust owners, not raw pointer registries.

```
trait GssapiClientFactory: Send + Sync {
    fn create_client(&self) -> Result<Arc<dyn GssapiClientProvider>>;
}
trait GssapiClientProvider: Send + Sync {
    fn start(&self, request: GssapiRequest)
        -> BoxFuture<'static, Result<(Box<dyn GssapiConversation>, GssapiStep)>>;
}
trait GssapiConversation: Send {
    fn step<'a>(&'a mut self, challenge: Vec<u8>)
        -> BoxFuture<'a, Result<GssapiStep>>;
}
enum GssapiStep {
    Send { token: Zeroizing<Vec<u8>>, final_client_response: bool },
}
```

`GssapiRequest` owns hostname, service, one std::time::Instant absolute deadline
and Arc<AtomicBool> cancellation. Factory creation is fast/no KDC. Each pool/client
receives its own root Session with isolated MEMORY/generation cache, sharing one
bounded worker executor. Each connection gets its own conversation/context and
holds a root Lease until context deletion. The exact concrete SDK naming is for
parent approval before vendor edits; these signatures describe the necessary
object-safe async boundary, not existing APIs.

`start` prepares credentials and initializes a context, returning both the owned
conversation and its explicit initial Send; an empty server challenge is never
overloaded as an instruction to create the initial context.

All context steps, GSS wrap/unwrap, and potentially blocking cleanup must retain
their owners while third-party C runs. A bounded worker job takes OWNERSHIP of
the context and input and returns them only after C returns; dropping the Rust
future abandons its result, never deletes/mutates an in-flight context. No
spawn_blocking-per-packet growth, borrowed stack FFI inputs, global pointer map,
pthread_cancel or promised hard cancellation. The existing Acquirer only runs
credential/prewarm jobs today; a context executor needs a separate narrow
extension before this design becomes implemented.

## RFC4752 conversation states

1. Context: fixed Kerberos mech, service@hostname, INTEG required; MUTUAL requested.
   gss_init_sec_context accepts only COMPLETE/CONTINUE_NEEDED. Send every output,
   including required empty client responses. Context-complete alone is NOT
   SASL-complete; never report Done at this stage.
2. LayerOffer: unwrap server token with MIT, require exact COMPLETE (no replay/
   sequencing supplementary status) and expected integrity policy; plaintext
   must be exactly4 bytes. Use the existing no-layer codec; no security-layer
   support offered by Kafka is silently invented. Nonempty authzid requires
   SASLprep by integrating caller; the initial fixture uses empty authzid.
3. FinalClient: MIT wraps the selected no-layer response with conf_req=false,
   default QOP, and validates returned protection state. Send token and mark it
   final_client_response=true. Still read the real SaslAuthenticate response;
   only broker error_code=0 allows the transport to return authentication success.
4. Any unexpected extra token/state, malformed frame, auth failure, cancelled/
   expired budget, or unsupported security layer fails closed. Keep the existing
   SASL frame/round caps. No credential/token/challenge bytes appear in diagnostics.

Current krafka `SaslAuthenticator::{new,initial_response,process_challenge,
is_complete}` explicitly rejects GSSAPI; `network/connection.rs` currently sends
initial/challenge tokens and checks broker responses. Integration must provide
an async GSS path without synchronously calling C from `initial_response`.
Use the existing absolute handshake deadline for provider+all reads/writes and
context steps (no reset per round). TCP connect, SASL handshake and context
creation must not each receive a fresh full max_wait budget. std/tokio Instant
conversion preserves the same point in time.

## Coordination boundary

Parent owns rdkafka::gssapi factory/provider/request/unsafe owned lease and Cyrus
connection guard, plus CLI property adaptation. Controller owns root generation/
FFI/context implementation and this fixture; offline owns verified static MIT/
Cyrus build and licensing; auth owns OAuth/other auth changes. No dynamic
libgssapi wrapper or extra Kerberos library instance is introduced. Final KDC
login needs its own frozen binary/code revision and evidence commit.
