# MIT KDC + Kafka GSSAPI first full acceptance

The combined-fix CLI passed the first full real KDC/Kafka matrix below. This
does not complete the remaining FILE/generation/isolation/slow-KDC queue.
Standalone9/16/18 tests are not substituted for broker authentication evidence.

## Combined-fix frozen CLI: passed

Product source ee9b343 (merge9f8b411 plus bridge), including DescribeConfigs77503ba
and context interop f54b2c9. Offline supplied the Rust1.88 check/build artifact;
controller independently copied it to
`/tmp/kafka-native-gssapi-ee9b343-fixed-frozen` and verified SHA256
`0589cd2f6be33312479ac91c6f34a3f29fd6e2e1833d95a1e4e1af7ced9cda5e`.
This is a glibc debug artifact, not musl/release/publication evidence.

Ran the exact command below with the frozen source fixture and same-source MIT
test tools. The optional independent root probe is supplemental; the successful
CLI ApiVersions request itself proves the real krafka route on THIS new binary.

```
python3 tests/fixtures/verify_gssapi_native.py \
  --binary /tmp/kafka-native-gssapi-ee9b343-fixed-frozen \
  --kafka-home /root/code/kafka-cli/.kafka/kafka_2.13-4.4.0 \
  --mit-prefix /root/code/kafka-cli-offline/target/evidence/gss-test-tools \
  --credential-probe /tmp/kafka-gss-rfc4752-probe-188-jdk-interop \
  --full-routes
```

Evidence `/tmp/kafka-native-gssapi-wmvotito`, summary status=passed,
login_verified=true, failures=[]; **29 recorded steps including setup** (not29
independent login scenarios). summary.json SHA256
`a9e888e1fb336b391fe16271e849153e61749501f3e5b06ecf07dbe0770fbad6`.

| Required behavior | Actual result |
| --- | --- |
| Java and native keytab login | both exit0; exact topic partition0/leader1/replicas+ISR[1] |
| Separate native producer/consumer | exits0, delivered and read exact native-gss-owned-payload |
| Native admin DescribeConfigs | exit0 |
| krafka ApiVersions on GSS listener | exit0, authenticated broker1 advertises SaslAuthenticate API36 |
| Independent root RFC4752 broker probe | exit0, GSS_RFC4752_BROKER_OK |
| Wrong keytab/principal and service | each native exit1 |
| Nonempty external kinit command | native exit2, private execution marker absent |
| bob Java/native same DescribeConfigs | Java exit1, native exit2, both authorization category |
| Actual bob identity | server authorizer log confirms User:bob denied DESCRIBE_CONFIGS |
| alice after negatives + administrator readback | both exit0, original keytab hash unchanged |
| Cleanup | owned broker143/KDC0 after TERM, no forced kill; all4 owned TCP ports independently confirmed closed |

The Java/native authorization exit-code difference is retained. No successful
exit with a per-resource authorization error is accepted. No old f6faf CLI result
is used as proof for the combined-fix binary. Historical failed baselines below
remain explicitly failed.

## Fixture execution

```
python3 tests/fixtures/verify_gssapi_native.py \
  --binary /absolute/path/to/frozen/kafka \
  --kafka-home /root/code/kafka-cli/.kafka/kafka_2.13-4.4.0 \
  --mit-prefix /root/code/kafka-cli-offline/target/evidence/gss-test-tools \
  --credential-probe /absolute/path/to/optional-frozen-test-probe \
  --full-routes
```

The optional probe is `GssapiAcquireProbe.rs`, built in the existing independent
controller-gss-context-prototype test crate. It imports that crate's real root
gssapi module, with tokio/zeroize and the same static MIT archives. Without a
second argument it tests acquisition/prewarm. With the owned broker port it
performs actual RFC4752 via root Conversation and bounded Kafka wire frames.
Only fixed success markers or safe stage/error enum/numeric codes are emitted;
no tickets, handles, keytab contents or JAAS are printed. It is diagnostic only,
not a product helper. The CLI never invokes it.

The fixture uses an owned dynamic-port loopback KDC/database and one bounded
Kafka4.4 broker. It never writes parent env or uses credential-selector env.
Each test child gets the private realm KRB5_CONFIG. The MIT tools' provenance.json
identifies the same verified1.22.3 source; production static archives were not
modified to build the test-only KDC tools.

Native success reads exact partition/leader/replicas/ISR JSON. --full-routes also
checks producer delivery + exact consumer value, a separate native admin request,
and authenticated krafka ApiVersions. Failed required protocol/authz cases are
collected to finish diagnostics, but final status/exit remain FAILED/nonzero.
No assertion is silently skipped. Nonempty kinit.cmd uses a private touch-marker
canary and must fail without creating it.

## Corrected fixture assumptions

MIT short-name qualification is separate from DNS canonicalization. Even with
dns_canonicalize_hostname=false, MIT sn2princ.c qualify_shortname may append the
OS domain to localhost. The private profile now sets `qualify_shortname = ""`
([MIT source](https://github.com/krb5/krb5/blob/krb5-1.22.3-final/src/lib/krb5/os/sn2princ.c)).
The initial native failure was independently reproduced by the root acquisition
probe as prewarm_service major851968/minor2529638919; the KDC requested an
unexpected qualified service name. The explicit private profile setting made
the same frozen native binary authenticate. Product hostname policy was not
changed, no alias principal was created, and no sleep/retry was introduced.

All-topic metadata can hide an unauthorized topic. Java ConfigCommand also
first checks topic visibility and can exit0 saying a hidden topic does not exist,
without issuing the intended DescribeConfigs request. The final negative setup
therefore grants bob only topic Describe (not DescribeConfigs). Java then really
calls the same API. The server's authorizer log must confirm User:bob Denied
DESCRIBE_CONFIGS; failed authentication is not accepted as authorization evidence.

## Frozen baselines and actual observations

1. Old native-only CLI f65cceb, SHA256
   bb483f73b15363a4f1405bdfed2a6958870237d3803df5e0fab200572cb6dd0b,
   frozen `/tmp/kafka-native-gssapi-f65cceb-frozen`.
   No protocol-wiring claim. Private profile correction enabled Java/native
   actual topic login; old full-negative attempts remained incomplete while
   correcting the bob visibility assertion. Do not label those whole runs passed.
2. Full-route pre-fix CLI bf48e9c, SHA256
   f6fafb2707b0a08168035aea54b097b96ea5be4eae6e63ea284b215b159e0b02,
   frozen `/tmp/kafka-native-gssapi-bf48e9c-full-frozen`.
   Evidence `/tmp/kafka-native-gssapi-6iy0pnqj`: Java/native login, native
   produce/consume/admin, keytab/service/kinit rejection and alice recovery passed.
   krafka ApiVersions failed before the context interop fix. bob Java ConfigCommand
   exit1 with authorization error; native same explicit DescribeConfigs exit0
   empty table despite server User:bob authorization denial. This run's final
   summary is FAILED, with the protocol and native-authz failures retained.
3. Independent root RFC4752 probe before interop:
   `/tmp/kafka-gss-rfc4752-probe-188-frozen`, SHA256
   e2273b7bfb9ac34328a09c9c5a01f696503341f2dd315b2c44fd14cc38c37c7f,
   actual broker login failed with Gss(InvalidOffer).
   After the narrowly scoped context interop candidate, probe
   `/tmp/kafka-gss-rfc4752-probe-188-jdk-interop`, SHA256
   6fd1a1a2bbfbc65503ad0064f6f98adc74f03f6c59fbf42ac04d6ce46c406c1e,
   completed actual broker SASL authentication in the same6iy fixture. This is
   independent root-context evidence, **not** a passed krafka CLI ApiVersions.

OpenJDK GssKrb5Server.doHandshake1 unconditionally includes recvMaxBufSize
(default65536) in its authenticated four-byte auth-only offer
([source](https://github.com/openjdk/jdk17u/blob/master/src/jdk.security.jgss/share/classes/com/sun/security/sasl/gsskerb/GssKrb5Server.java)).
The strict RFC codec rejected this. Candidate2721b644 only ignores the unused
server buffer in the Kafka context when selecting no SASL layer; response stays
01 00 00 00. Original strict helper and its rejection test remain intact. GSS
authentication, exact length, known flags, INTEG, QOP and confidentiality checks
are unchanged. Parent merged that candidate as f54b2c9 and independently fixed
DescribeConfigs resource errors as77503ba. The new combined-binary acceptance
above completes this initial full-route gate.

Every completed attempt cleaned only its owned process groups: broker143/KDC0
after TERM, no forced kill. Baseline evidence directories remain private700.
No other worktree service/container was touched; credentials stay in private
test assets, not summary output.

## Real FILE cache follow-up: passed

Ran only the FILE-cache phase, using the SAME frozen CLI0589cd2f/sourceee9b343,
fresh owned MIT KDC/Kafka, and `--file-cache-only --credential-probe
/tmp/kafka-gss-file-probe-188-frozen`. No whole full-route matrix was repeated.

The Rust1.88 test probe uses MIT gss_store_cred_into against its real Lease to
create a dedicated absent FILE cache with default_cred=false. This is test setup,
not a new product API, dynamic wrapper, kinit helper or default-cache selector.
Probe SHA256 `74cd9528cb68b26bf6e85f30e0773a3206baa89cbc43e6c2f81c6023d5f1ac0b`.

Evidence `/tmp/kafka-native-gssapi-q3d8noxv`, status=passed, phase=FILE-cache,
failures=[]. Native Cyrus exact partition readback and krafka ApiVersions both
exit0 using only principal+explicit FILE ccache (keytab property removed). A
different desired principal against that same FILE is rejected with exit1.
Source FILE SHA256 before and after all three attempts is identically
`89099e95c91c4395701d0bc13f5150be9894d92fd008191e509bfec0d1db0e5e`.
No source initialization, modification or deletion was accepted. The owned
private FILE remains evidence under its700 directory; contents are not logged.
Owned broker143/KDC0 after TERM, no forced kill.

Probe compiled against the existing same static MIT prototype using Rust1.88.
Existing prototype lib/tests (including the probe) pass strict1.96 Clippy,
rustfmt and Python AST checks. No product/Cargo/vendor file changed for this phase.

## Real generation + root client isolation follow-up: passed

Executed only --generation-isolation-only with the same frozen CLI0589cd2f used
for owned-broker setup and the independently frozen Rust1.88 probe
`/tmp/kafka-gss-lifecycle-probe-188-final`, SHA256
`c24ac45eb59d7fdd6bfb4e60755328f57d61143b8ab3179d8a52f450bf27892b`.
Final evidence `/tmp/kafka-native-gssapi-hqk0a9po`, status=passed,
phase=generation-isolation, failures=[]. Both lifecycle driver cases exit0.

Dedicated KDC policy limits alice's ticket to20seconds. The probe checks actual
MIT lifetime <=30seconds, so Session's existing refresh threshold causes real
second keytab acquisition without a sleep or test-only product reset hook.
Old/new raw handles are distinct while both leases are held (values not printed).
The probe checks their actual MIT principal/lifetime internally; after dropping
the Session and newer lease, the old lease still queries successfully in MIT.
This exercises actual credential ownership, not a null-handle sentinel.

Two separate root Sessions share one bounded2-worker Acquirer and acquire
alice/bob concurrently in the same process. Actual MIT display-name values are
compared internally to the requested distinct principals, never emitted. Their
handles differ; leases remain valid after both Sessions are dropped. The owned
KDC records5 real AS_REQ ISSUE events across the two scenarios; both input
keytab hashes remain unchanged. broker143/KDC0 cleanup after TERM, no forced kill.

Scope is explicitly the real per-client ROOT Session and generation layer.
This probe does not instantiate two rdkafka NativeClient objects. SDK/Cyrus
factory/fork/connection-lease tests are separate evidence; do not relabel this
case as concurrent full NativeClient isolation. Existing same small prototype
strict1.96 lib/tests (including probe) passes; Python AST/rustfmt/diff checks pass.
No product/Cargo/vendor edit was needed.

Next finite checks after this phase: slow KDC/cancellation budget and source-backed renewable-cache API
assessment. No Cartesian/version expansion or permanent exclusion of renewal.
