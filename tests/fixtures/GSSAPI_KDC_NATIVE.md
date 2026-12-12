# MIT KDC + Kafka GSSAPI acceptance (provisional)

**Not complete.** This snapshot freezes fixture corrections and failed-baseline
evidence. The combined product fixes still require a new frozen CLI full run.
Standalone9/16/18 tests are not broker authentication evidence.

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
DescribeConfigs resource errors as77503ba. New combined-binary validation remains
pending at this provisional snapshot.

Every completed attempt cleaned only its owned process groups: broker143/KDC0
after TERM, no forced kill. Baseline evidence directories remain private700.
No other worktree service/container was touched; credentials stay in private
test assets, not summary output.

Next finite checks after combined full-route pass: source FILE cache hash
unchanged, keytab reacquisition/old-generation lease lifetime, two-client
isolation, slow KDC/cancellation budget, and source-backed renewable-cache API
assessment. No Cartesian/version expansion or permanent exclusion of renewal.
