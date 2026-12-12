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
