# Native JMX core acceptance

Product JRMP and Java serialization handling is Rust. Java is only the dedicated
test MBean server and independent standard JMX client oracle. No broker, Java
helper process, Python helper or external JVM is used by the product command.

Core implementation da1b6fd (parent 16dcd2a), parent CLI integration 7ac5119;
worker merge 6ad7222. Actual debug/bundled binary
`/tmp/kafka-native-jmx-core-bin` SHA256:
`293c15c84c7249fb584f6add9e3821d5f9b499ccce5d182c497d1af7385bf837`.

2026-12-12 real acceptance: `/tmp/controller-jmx-core-live.log`, dedicated evidence
`/tmp/kafka-native-jmx-i_35fh8g`. Both plain and password-authenticated services
passed actual long=42, string, int[3], boolean attribute reads, standard Java
oracle equality, missing-attribute and missing-object remote exceptions, and bad
password refusal. Native JSON preserves row errors and returns nonzero for query
failures; authentication failures have explicit sanitized diagnostics. No test
credential appeared in captured output.

Each successful/failed native query was followed by the Java oracle opening its
own session and reading ConnectionCount=1. Thus the native session had actually
closed after both success and per-attribute failures. Cleanup records two test
servers with exit_code=0, forced=false; no fixture/server process remains. Ports
were dynamically allocated. No other workspace or container was changed.

Five actual exported unit tests passed, including a captured real registry stub
and all 225 truncation prefixes, unknown handles, oversized blocks, modified UTF
null/supplementary characters and malformed input, URL IPv6 and ObjectName codec.
Logs: `/tmp/controller-jmx-unit.log`; Rust 1.88 native library check passed in
`/tmp/controller-jmx-check188-final.log` using the worktree's dedicated
`target/msrv188-jmx` (JOBS2). Earlier incomplete cache generation errors are not
MSRV results. This is not musl, release, publication or a whole-broker regression.

The initial core explicitly supports exact names, explicit scalar/string/array
attributes and one-shot plain UnicastRef transport. Standard TLS, wildcard/name
discovery, all-attribute metadata and continuous polling/DGC are the remaining
authorized implementation queue, not completed capabilities. Arbitrary custom
Java socket factories or custom serialization requiring Java execution must be
distinguished from the standard protocols, rather than presented as C SDK limits.

Reference source: Kafka 4.4 JmxTool uses JMXConnectorFactory, queryNames,
getMBeanInfo/getAttributes. The native route is registry.lookup -> RMIServer
newClient -> RMIConnection getAttribute -> close. Method hashes were checked
against the installed JDK's standard stubs, not guessed from Kafka API numbers.

## Standard TLS acceptance

Product 6783c66 implements standard UnicastRef2/SslRMIClientSocketFactory with
existing krafka TLS APIs, no dependency/vendor/auth changes. `--jmx-ssl-enable`
selects registry TLS; returned stubs independently select standard remote TLS.
`--jmx-config` reads native SSL properties via the existing configuration loader.
CA and hostname checks remain enabled. Arbitrary custom Java socket factories
are explicitly distinguished from the supported standard SSL factory.

Frozen debug/bundled `/tmp/kafka-native-jmx-tls-bin` SHA256:
`538a46f09f56e169c09632572f57452608853aac7c6d8d4c552d6cf2b2d8f0b5`.
Real evidence `/tmp/controller-jmx-tls-live.log`,
`/tmp/kafka-native-jmx-tls-9atjmy3z`:

- Plain registry with SSL remote stub and SSL registry with SSL stub both read
  actual values under password authentication, with Java oracle/session close.
- Wrong CA produced exactly one observed TLS TCP connection, prefix
  `16030100d5`, and no plaintext downgrade/retry or JMX session.
- Advertised 127.0.0.2 endpoint with certificate valid only for 127.0.0.1 was
  rejected by both Rust and Java. Independent local server channel read COUNT 0.
- Mandatory client certificates accepted the configured native PEM identity;
  absent identity was refused and the local server channel again read COUNT 0.

Four dedicated servers exited zero, forced=false. A previous fixture iteration
incorrectly expected Java to accept a wrong hostname; that run is preserved as
failed under `/tmp/kafka-native-jmx-tls-exs_zd1n`, not counted as a product defect
or passing full acceptance. The corrected oracle retains strict rejection.
The same five groups, including mandatory client identity, passed on JDK17 in
`/tmp/controller-jmx-tls-jdk17.log`, directory
`/tmp/kafka-native-jmx-tls-5hecystm`. Its four dedicated servers also exited zero
without forced cleanup. Java, javac and keytool fixture workloads are explicitly
bounded to 128 MiB heaps and two active processors.

The same frozen binary passed the original plain/auth core regression in
`/tmp/controller-jmx-tls-core-regression.log`, directory
`/tmp/kafka-native-jmx-5gemodsg`, both servers exited zero without forced cleanup.
Strict library/wrapper Clippy and Rust1.88 incremental native check passed in
`/tmp/controller-jmx-tls-clippy.log` and `/tmp/controller-jmx-tls-check188.log`.
If TLS verification fails after a session exists, later attributes are explicitly
not attempted and close is reported unverified; no verification retry occurs.
This failure is never represented as a completed/closed successful query.

## Shared transport entry and empty configuration

425fb07 replaces only the two public TLS calls with
`build_transport_connector`/`connect_transport`; no provider implementation,
selector or deadline is copied into JMX. The generic I/O bridge accepts the
shared `MaybeSecureStream`. cc29e08 also routes an absent `--jmx-config` through
`protocol_auth` with empty SSL properties, so later shared policy applies to
both file and no-file clients. The public SDK rustls APIs/default are unchanged.

N03 adapter RSA/mTLS baseline passed the existing five TLS groups plus plain/auth
core at `/tmp/controller-jmx-shared-tls-live.log` and
`/tmp/controller-jmx-shared-tls-core.log`; six dedicated servers exited zero,
without forced cleanup. Adapter frozen binary SHA256:
`aa143aae42324b664d6c07c2f92d8df078d6b8aa024ce39e5669e02c09123543`.

The empty-configuration follow-up additionally performs real TLS queries with
no `--jmx-config`, providing the dedicated CA only via process-local
`SSL_CERT_FILE`/`SSL_CERT_DIR`. Both registry+remote TLS and remote-only TLS read
the actual values and close their sessions. The five TLS assertion groups and
plain/auth core again passed in `/tmp/controller-jmx-empty-policy-tls.log` and
`/tmp/controller-jmx-empty-policy-core.log`; directories
`/tmp/kafka-native-jmx-tls-oa932epe` and `/tmp/kafka-native-jmx-52k0tida` record
all six server exits zero, no forced cleanup. Frozen debug/bundled binary SHA256:
`2649fa06c37043fc9bafe9204b333a385c455218f13f596e7d5a861899ac0acc`.
Strict library/wrapper Clippy passed in
`/tmp/controller-jmx-empty-policy-clippy.log`.

These are RSA baseline routing checks, not completion of N15 algorithm-policy
regression. Server-only Ed448 and DSA actual JMX query evidence remain a separate
authorized follow-up after auth freezes N15. No rustls algorithm restriction is
presented as physical impossibility.

## Name discovery and batch omission

e316702 adds standard queryNames/getAttributes, exact or wildcard selections,
overlapping-pattern deduplication and absent-object-name discovery. Server-side
ObjectName matching remains authoritative; quoted wildcard escape detection is
used only for the original tool's empty-result behavior. Standard collection
element counts are checked: a valid empty batch is distinct from malformed or
truncated list/set data. Long strings and String[] use standard serialization.

The initial core's per-field getAttribute error behavior is superseded by the
official batch contract: failed or missing getters are omitted from the actual
returned AttributeList, without per-field retries or invented null successes.
Exact missing-only selections consequently return exit zero and empty data;
no matching objects and actual RPC/auth/TLS errors remain nonzero. Existing
core fixture assertions were updated only after the same owned endpoint's
official Kafka 4.4 JmxTool and standard Java batch oracle confirmed this behavior.

The real fixture `verify_native_jmx_discovery.py` compares native values to the
official tool and independent queryNames for wildcard, ?, overlapping inputs,
discovery, failed getter/missing getter and mixed subset. It also runs the old
frozen binary on the same server to record its missing discovery and old
getAttribute behavior. Session cleanup is checked before/after EVERY native
invocation by connection ID sets; no new native session may survive. Older
official CLI sessions may expire without masking a native leak.

One genuine original renderer quirk is recorded: no object-name means a null
query that the original does not classify as a pattern. When unrelated beans
lack the requested attribute, its expected-column gate suppresses stdout while
exit remains zero. Native JSON returns the actual retrieved subset. The fixture
records original no-filter suppression, and compares values with original
explicit `*:*` (the same backend selection) and Java queryNames(null). This is
not claimed as byte-equivalent legacy rendering or as backend API failure.

All four live groups plus plain/auth core regression passed in
`/tmp/controller-jmx-discovery-live.log` and
`/tmp/controller-jmx-discovery-core.log`; dedicated directories
`/tmp/kafka-native-jmx-discovery-82yklhuk` and
`/tmp/kafka-native-jmx-xqa3vp4m` record successful unforced server exits.
Eight actual exported unit tests and Rust1.88 library check passed in
`/tmp/controller-jmx-discovery-unit.log` and
`/tmp/controller-jmx-discovery-check188.log`. Strict lib/wrapper Clippy passed
after the mechanical selection-borrow correction. Whole-tree Clippy initially
reported separately owned old-snapshot java_pattern tests; parent has since
fixed those. No other agent's source was edited to resolve them.

The final debug/bundled artifact `/tmp/kafka-native-jmx-discovery-bin` binds to
e316702 (including the mechanical borrow correction), SHA256
`ed6814d6319e95c7b6b37a4daaf6f89ccdfdae412de8051d62c52183d3cd1127`.
Its final same-endpoint replay is `/tmp/controller-jmx-discovery-final-live.log`.
All four groups passed there; directory
`/tmp/kafka-native-jmx-discovery-sjzb1lzv` records exit zero without forced cleanup.
Allattrs and continuous/DGC remain the next implementation steps; discovery
does not constitute completion of the full JMX queue.
# Metadata-driven all attributes and standard open data

## Continuous queries and distributed reference lifetime

`verify_native_jmx_polling.py` owns a Java server with a one-second DGC grant,
a loopback forwarding proxy, and native polling processes. It checks changing
real getter values with a 1.5-second polling interval, plus a 2.2-second getter
that triggers GC. Proxy evidence requires repeated real dirty operations,
four clean operations for the two sessions' server/connection references, and
DGCAck. SIGINT must return zero and leave no session. The proxy and server are
stopped only within this fixture's resource scope.

The first direct async-entry harness run passed at
`/tmp/kafka-native-jmx-polling-5sp3bqax` (cleanup exit zero, no force). This
demonstrates the module entry, and is not a claim that the historical sync CLI
dispatch handles signals. The committed integration wrapper requires the CLI
dispatch to await `execute_with_signals`; final CLI evidence is recorded
separately after that parent wiring. Ten selected JMX unit tests passed;
Rust 1.88 library check and bundled strict library Clippy passed.

With shared N15 native TLS policy, the existing five TLS groups passed at
`/tmp/kafka-native-jmx-tls-u9j8mknf`. The fixture accepts the shared backend's
normalized verification error while retaining the exact Java hostname oracle,
bad-CA single-TCP/no-downgrade assertion and zero-session checks. This RSA
fixture is not Ed448/DSA algorithm evidence.

The native all-attributes path calls real `getMBeanInfo`, then standard batched
`getAttributes`. It preserves batch omission of unavailable/throwing getters.
Serialized standard maps, lists, sets, `CompositeDataSupport`,
`TabularDataSupport`, enum constants and class names are decoded as bounded
data. Unknown serializable objects expose explicitly tagged serialized fields;
this does not execute Java `readResolve`, constructors or `toString`.

`verify_native_jmx_allattrs.py` passed against an owned Java 21 server at
`/tmp/kafka-native-jmx-allattrs-xuym1bmz`: actual metadata/batch names matched
an independent public Java client; real compound/map/list/enum/Class values
were checked; JVM heap CompositeData and system-properties TabularData were
read; all discovered platform beans and attributes completed. Each native
query left no additional session. The owned server exited zero without force
(`cleanup.json`). This stage does not claim continuous/DGC or N15 algorithm
matrix completion.

## Final CLI DGC and N15 signing-algorithm evidence

The formal CLI (parent async dispatch included) was built at worker merge
`43a13ef61597cbf3929da063ba0debb877a7051f`, debug/bundled, Rust 1.96. Frozen
artifact `/tmp/kafka-native-jmx-dgc-algorithms-bin` SHA256:
`f2d55dd34f6286f49c11a8e15abdab7d57fe62962840f1e5307333cd1ad743d4`.
Later test ordering/fixture/document edits do not change runtime behavior.

Formal CLI short-lease Tick/Slow/SIGINT and actual proxy dirty/clean/DGCAck
all passed at `/tmp/kafka-native-jmx-polling-fugw2pvp`, log
`/tmp/controller-jmx-dgc-final-live.log`. The owned server exited zero without
force, with no surviving session. This supersedes harness-only signal evidence.
The same binary also passed all three metadata/open-data groups at
`/tmp/kafka-native-jmx-allattrs-bx9qsyur`, log
`/tmp/controller-jmx-final-allattrs-live.log`, cleanup exit zero/no force.

`verify_native_jmx_algorithms.py` requires the encrypted synthetic key-oracle
directory (`NATIVE_KEY_ALGORITHM_ORACLE_DIR` for its ignored Rust wrapper).
It reads source JKS files only, makes owned copies, and replaces clientAuth
certificates with real serverAuth + IP/DNS SAN certificates signed by owned
test CAs. Java private-key SHA256 before/after matches the frozen oracle;
no plaintext server key is exported. Test CA keys are removed after signing.
The product still uses only the shared protocol TLS policy and narrow native
transport API, with no JMX-specific cipher/backend selector.

Both Java 21 and Java 17 completed the final fixture:

- Java 21 `/tmp/kafka-native-jmx-algorithms-pt9s1l9y`, log
  `/tmp/controller-jmx-algorithms-final-live.log`.
- Java 17 `/tmp/kafka-native-jmx-algorithms-4b4ueo5z`, log
  `/tmp/controller-jmx-algorithms-final-jdk17-live.log`.
- Ed448 TLS1.3 returns actual 42/name with explicit CA and with no config file
  through shared policy (scoped test CA environment). Slow TLS polling survives
  a one-second DGC grant, returns increasing real values, exits zero on SIGINT
  and leaves no session.
- DSA TLS1.2 with explicit modern DHE-DSS AES-GCM ciphers returns 42/name;
  an independent standard Java JMX client agrees. Wrong-CA controls retain the
  positive case's cipher configuration, changing only trust anchors.
- Five refusals: Ed448 wrong CA/hostname; DSA wrong CA/missing explicit cipher;
  DSA-only server restricted to TLS1.3. The latter's owned server log explicitly
  records `No available authentication scheme`. This is actual peer refusal,
  not inferred from a generic SDK error.
- All four owned servers per JDK exited zero without force; every query/refusal
  and interrupted poll was checked against the local empty-session oracle.
  No broker, global security-level/provider/environment change, musl build or
  publication was involved.

## RC2 missing-oracle wiring: self-contained fixture correction

The rc2 Kafka4.4 wrapper failed before TLS because the optional external
NATIVE_KEY_ALGORITHM_ORACLE_DIR asset was required. This was not a TLS query
failure. The wrapper now passes that directory only when explicitly supplied.
Without it, the existing algorithms fixture creates a dedicated owned oracle
directory, generates encrypted Ed448/DSA PKCS12 stores with keytool, and invokes
the same `kafka-jks/KeyAlgorithmOracle.java` used by the auth fixture. Java
roundtrips each key through JKS/JCEKS/PKCS12 and records its private-key digest.
The existing real serverAuth/SAN conversion, key-identity comparison, queries,
negative controls and session/cleanup assertions are unchanged. No auth broker
matrix or product helper is introduced; no plaintext signing key is exported.

Targeted run with the oracle environment unset, Java21.0.11, and the existing
frozen CLI `/tmp/kafka-gss-renew-06b500f-frozen`, SHA256
`93dce0a4348462ea9ce8b38443dbc21c3bbeda99204b77b9dc191c75c11e1096`,
passed at `/tmp/kafka-native-jmx-algorithms-xygydjmb`. This is explicitly the
existing 06b500f debug artifact, not a new rc2 binary build or proof that the
Rust ignored wrapper has been recompiled locally. Python AST, rustfmt check
for the wrapper and git diff check passed; no large build was run.

Actual Ed448 TLS1.3 explicit/no-file queries, slow polling beyond the short
lease and SIGINT0, wrong CA and hostname refusals, DSA TLS1.2 explicit-cipher
query plus independent Java equality, missing-cipher/wrong-CA refusals and
actual TLS1.3 DSA server refusal all passed. Four dedicated JVM servers exited0
without force and no surviving session/process. cleanup.json SHA256
`c9efcc2c0f45a1de60926b0003d370200b848e0100c5394619b95f4121b07f6a`.
The parent release's Java17 actual wrapper execution remains separate CI
acceptance; no old /tmp oracle is required or silently substituted.

Rust 1.88 library check, ten actual selected JMX unit tests, formatting, and
bundled strict lib/integration-wrapper Clippy passed. The later `cfg(test)`
Clippy ordering correction is a separate mechanical test-module move, not an
algorithm/runtime change. These artifacts are debug acceptance evidence, not
release builds or proof of arbitrary third-party Java serialization execution.
After that mechanical move, bundled `clippy --lib --tests -- -D warnings`
also passed, including library `cfg(test)` and integration targets; log
`/tmp/controller-jmx-test-cfg-clippy.log`.

