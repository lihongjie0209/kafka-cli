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
