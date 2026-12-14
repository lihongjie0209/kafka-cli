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

## Actual same-process NativeClient lifecycle: passed

This separate case closes the SDK-layer gap above. Offline compiled the ordinary
root test target with native-gssapi/Rust1.88, source
`1fbfc2f11f425967b055a6f6dd88e1ec7e553c1b`. Controller independently froze
`/tmp/kafka-gss-sdk-1fbfc2f-frozen`, SHA256
`dd962c0f43fc1543748710801acce59838f16decd4e615c44ffebb6fc8508319`.
It is a real test ELF linked to kafka_cli/rdkafka, not the standalone prototype.
The same root-library acceptance driver was also copied/verified separately as
`/tmp/kafka-gss-root-probe-1fbfc2f-frozen`, SHA256
`2a4aacc62edca088f2f21e5e32f1a565a7534b7e8e05aaba81c2b5d79d396545`;
future FILE/generation reruns use that actual-root driver, not old prototype bins.

```
python3 tests/fixtures/verify_gssapi_native.py \
  --binary /tmp/kafka-native-gssapi-ee9b343-fixed-frozen \
  --kafka-home /root/code/kafka-cli/.kafka/kafka_2.13-4.4.0 \
  --mit-prefix /root/code/kafka-cli-offline/target/evidence/gss-test-tools \
  --sdk-probe /tmp/kafka-gss-sdk-1fbfc2f-frozen --sdk-lifecycle-only
```

Private evidence `/tmp/kafka-native-gssapi-vb5l_hyw`, summary=passed,
phase=SDK-client-lifecycle, failures=[], sdk_pid=1925134; summary SHA256
`13f3f629c37878cf843bb7b815d37c74ae345349ed4cbf476206e5ec9c3ddadc`.
The fixture requires the actual ignored test's success marker, so a feature-off
zero-test executable cannot count as passed.

The test constructs two real Native AdminClient objects via public
kafka_cli::config::client_config and concurrently calls DescribeConfigs. Alice
reads cleanup.policy; bob must return exactly the per-resource
TopicAuthorizationFailed variant, not an arbitrary top-level/network failure.
After Alice is dropped, alice_config.clone creates a fresh NativeClient; Alice
again succeeds while the still-live Bob client again gets the same authorization
rejection. All clients/configs/runtime are dropped before the final stage marker.
The six stage records belong to the same actual PID. No token or handle is logged.

The broker has no earlier Bob RPC in this exclusive phase. Additionally Python
snapshots authorizer-file offsets before launching the Rust test and checks only
new bytes appended during that execution: two real User:bob DESCRIBE_CONFIGS
denials were observed. Earlier Java/native denial logs cannot satisfy this case.
The Rust test only reads fixture env for endpoint/config paths/stage file; it
does not read credential-selector env or mutate process env. Realm profile is
the existing private child KRB5_CONFIG as documented above.

Owned broker143/KDC0 after TERM, no forced kill. The CLI0589cd2f is used for owned
broker readiness/setup; SDK identity/lifetime assertions come from the separately
frozen actual-root test ELF, without treating the two artifacts as one source tree.

Next finite checks: slow KDC/cancellation budget and opt-in renewable-cache native
implementation/real API acceptance. No Cartesian/version expansion.

## Renewal runtime checkpoint: blocked; development stopped by request

The final attempted renewal phase used actual-root driver source
`6d25080e10cd0e939fc7e741a732925f34d29371`, SHA256
`34536bb80693fcfce6bd3dffecd902d362bceaaf02b9d34c3e7fa18cbf5a65ac`,
and CLI source `06b500f1cbda13a46b040ce5ad5fb1385a95bded`, SHA256
`93dce0a4348462ea9ce8b38443dbc21c3bbeda99204b77b9dc191c75c11e1096`.
Private evidence is `/tmp/kafka-native-gssapi-65nwn42y`.

Actual source TGT metadata was now=1797094171, end=1797094191,
renew_till=1797094291. The first renewed result was now=1797094172,
end=1797094192 with the same renew_till: an observed one-second extension.
Both subsequent native Cyrus and protocol API readbacks exited zero.
The retained-generation case then failed its strict extension assertion;
the exported before/after TGT ends were both 1797094192. This is NOT a
passed retained-generation/old-lease acceptance case. The existing driver uses
an OS-clock tick predicate; its relationship to MIT/KDC time remains unresolved.
No proposed clock-predicate or diagnostic driver iteration was implemented.

The source FILE was restored, no temporarily-unavailable file remained, and
the failure path checked the protected source hash. Cleanup recorded broker
exit143 and KDC exit0, both after TERM without forced kill. No fixture process
remained at the stop checkpoint.

The committed renewal phase assets preserve strict end advancement and source
recovery/hash checking in finally, including subprocess timeout failures.
KDC-denied renewal, nonrenewable and expired-cache branches were NOT reached
and remain pending, as do slow-KDC/cancellation and runner acceptance. These
assets are retained as incomplete tests, not successful delivery evidence.
No further runtime round or product change was made after the stop request.

## Resumed finite renewal acceptance: passed

Following explicit resumption, fixture-only commit
`e4c62fd4f4e0cbfcb5620943c92026bc1555ec3f` changed the generation tick
predicate to the actual same-MIT cache_tgt_times clock, under the original
absolute deadline. It also records independent fixed stages and numeric times.
The strict `after.end > before.end` assertion remains unchanged; no renewal
product change was needed. The prior failed run above remains failed evidence.

Actual-root driver source `7c39764444f4382dc0f9f8570e166c08b16c3ab6`,
SHA256 `5bac10ab8ba50267682d6caded4a61e7c2bd956ac2b1b61e004e961413c7df75`,
was independently copied to `/tmp/kafka-gss-renew-probe-7c39764-frozen`.
CLI remains the previously frozen 06b500f/93dce0 artifact above. Run:

```
python3 tests/fixtures/verify_gssapi_native.py \
  --binary /tmp/kafka-gss-renew-06b500f-frozen \
  --kafka-home /root/code/kafka-cli/.kafka/kafka_2.13-4.4.0 \
  --mit-prefix /root/code/kafka-cli-offline/target/evidence/gss-test-tools \
  --credential-probe /tmp/kafka-gss-renew-probe-7c39764-frozen --renew-cache-only
```

Private evidence `/tmp/kafka-native-gssapi-ek9lpz2m`: passed, failures=[],
28 recorded cases including setup. Summary SHA256
`3da0b171cfdf537cbb506f9e40443b3ad1be66e0753ae7c74e9dce33cc583390`.
Initial source now/end=1797211694/1797211714, renewed result
1797211695/1797211715; renew_till stayed 1797211814. Native Cyrus and
protocol API readbacks both succeeded. Same-session generation recorded
before now/end=1797211695/1797211715, MIT tick=1797211696, and after
now/end=1797211696/1797211716. Independent stages confirmed source absent,
distinct fresh credential, both identities valid, old lease valid after owner
drops, source restored, and the final success marker.

KDC-denied renewal returned renew_cache Kerberos code -1765328377 with an
additional real TGS_REQ; native client also failed. KDC policy was restored.
Actual nonrenewable TGT was rejected with CacheNotRenewable. After its real
expiry, opt-out cache acquisition and native client both failed. All these
negative cases exited1. Source hashes were checked on every exit path:
renewable `a1521bf28384d954ecde363e990dec0468b606dcaf3a7c24e263ad9b2fc4712d`,
nonrenewable `b3f43579799eb5927c562a4633adb833fd697c31eb160cad8e6e24424c4ac221`.
No held source remained. Broker143/KDC0 after TERM, no forced kill and no
fixture process remained. Slow-KDC deadline/cancel/late-result acceptance is
still a separate pending task; this pass does not claim hard C-call interruption.

## Real slow-KDC deadline/cancellation: passed

Driver source `29e7277a1fcd9f91c923eaafabafb4835bd90ae0`, independently frozen
at `/tmp/kafka-gss-slow-probe-29e7277-frozen`, SHA256
`785db810efa45481bedbdec5f61ed16fb51c5c2386dea99027ef8df55810d1fc`.
The CLI remains 06b500f/93dce0 above. Run the same fixture with that driver and
`--slow-kdc-only` instead of `--renew-cache-only`.

Private evidence `/tmp/kafka-native-gssapi-tg86clwq`, summary passed/failures=[],
SHA256 `d2b4ebcab3c52ee215940c7576eb73d830aa3783a4ea76445d2045fef89b4da0`.
Each case creates an independent sole worker and one queued slot. No default
probe worker pool is created on this early branch. The TCP gate reads a complete
actual MIT request before signaling entered, and does not connect/forward to
KDC until the driver records that the caller returned. Payloads are not logged.

Deadline caller returned at elapsed1500ms; running cancellation at elapsed5ms.
Both cases also require queue overflow Busy and queued cancellation. After
release, the same worker successfully acquires another real credential whose
MIT identity is checked. Each private KDC audit window has exactly two AS ISSUE
events (late running acquisition plus fresh acquisition), and two gate TCP
connections; the cancelled queue item did not issue a ticket. The detached C
operation owns its inputs until return, and its expired/cancelled result cannot
be returned as a successful caller credential. This does NOT claim blocking C
was interrupted, or zero KDC side effects after caller timeout.

After credentials/pool are dropped, the driver requires its gss-acquire thread
to disappear from /proc/self/task under a two-second bound. Both gate accept
and forwarding threads are joined. Broker143/KDC0 after TERM, no forced kill,
no owned broker/KDC/probe process left. This closes the finite real slow-KDC
queue; cross-architecture runner integration is a separate adapter check.

## Explicit target runner adapter

The final fixture option `--runner` takes a literal argv prefix for the CLI,
credential probe and SDK probe paths only. Host Java and supplied MIT KDC tools
are never prefixed. Example suffix: `--runner qemu-aarch64 -L /sysroot --`.
Options for the fixture itself must precede --runner. Bare -- and tokens with
spaces remain separate literal arguments; no shell splitting or environment
mutation is used. Default empty prefix preserves ordinary execution.

`PYTHONDONTWRITEBYTECODE=1 python3 tests/test_gss_fixture_runner.py` passes four
pure argv tests: default behavior, literal REMAINDER including bare --, all
three target types, and host-tool exclusion. Python argparse alone discarded
the bare separator, so the adapter splits the explicit final option boundary
before parsing. No local musl/QEMU runtime was executed; remote architecture
acceptance remains the parent CI's responsibility.
