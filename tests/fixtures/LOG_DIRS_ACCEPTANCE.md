# Directory-level log-dirs acceptance

Empty directories and failed directories are preserved as rows with actual
broker/path/error/volume capacity and null topic/partition/size/lag/future fields.
Nonempty partition rows retain their existing JSON field values and types;
the table uses `-` for absent partition data, not an invented partition zero.

The command uses an in-process negotiated DescribeLogDirs request rather than
the SDK convenience loop, which logged and skipped request/decode/top-level
errors. These failures now propagate instead of becoming an empty success.
Directory-level errors remain returned query data and retain exit 0, matching
the original LogDirsCommand. Top-level failure is a command failure. No auth,
controller or SDK implementation is changed by this fix.

Reference: Apache Kafka source
`89ccd6a1260130e1a5ea83a0aa98a7d397482ace`,
`tools/src/main/java/org/apache/kafka/tools/LogDirsCommand.java`, whose JSON
retains logDir/error/partitions even when the partition list is empty.

```sh
python3 tests/fixtures/verify_log_dirs.py --binary NATIVE_BINARY --kafka-home KAFKA_4_3_1 --keep
```

Or set `KAFKA_OPERATIONS_TEST_HOME` and run
`cargo test --test kafka_log_dirs_integration --locked -- --ignored --nocapture`.
Python and official Java are test tools only. The native command has no external
runtime helper.

The real Kafka 4.3.1 fixture starts a broker with two actual log directories.
Native and original queries first return both truly empty directories. A native
synchronous produce then writes an acknowledged value to a real partition log;
the fixture checks its physical bytes and both tools report the populated
directory plus the remaining empty directory.

A framed TCP proxy retains real original responses. It rewrites only advertised
broker ports in Metadata/DescribeCluster so clients cannot bypass the proxy,
and can lower only the advertised DescribeLogDirs maximum to v1/v2/v3/v4.
The broker actually processes each requested version. For each version, a
KafkaStorageException (56) injected on the existing empty directory remains
visible alongside the healthy partition directory in both implementations;
both exit 0. This is wire fault injection, not a claim that a physical disk
failed or that an authorizer refused these requests.

The remaining native/original pair receives a valid top-level error 31 with
zero results, and both fail with an explicit ClusterAuthorization error.
Two native-only cases truncate the actual response or close the socket after
the broker responds. Both fail without panic or successful empty JSON output.
Malformed/inconsistent frames with simultaneous top errors and successful
directory results are not used as the official authorization oracle.

Acceptance totals 16 invocations: 7 original and 9 native. Retained artifacts
include native/original outputs, binary hash, actual partition data, per-case
proof, original/mutated response bytes and negotiated versions. Proxy connections
and listener close, and the broker terminates without forced cleanup. Two focused
unit tests additionally check that null directory rows do not fabricate partition
zero and that populated rows retain their JSON shape. These supplement the real
broker/proxy acceptance rather than replacing it.
