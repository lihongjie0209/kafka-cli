# Older broker management regression (2026-12-12)

No product defect was found in this round. The change adds a focused real older
broker fixture rather than changing runtime behavior or the global CI matrix.

## Reproduction

```sh
python3 scripts/test-acl-legacy.py /absolute/path/to/kafka /path/to/kafka_2.13-3.6.2
```

Use an official Apache Kafka 3.6.2 distribution and a JDK supported by that
distribution. Java starts only the test broker. Python is only a test driver and
wire-version proxy; neither is a feature runtime dependency of the Rust binary.
The fixture creates temporary files, dynamic loopback ports and a single KRaft
broker/controller, then terminates the process and closes proxy listeners.
Only API keys and versions are recorded; SASL frames/secrets are never logged.

The proxy lowers only the advertised maximum for Describe/Create/DeleteAcls
(29/30/31) to v1, then v2. All other capabilities and all broker authorization
responses remain unchanged. The broker advertises the proxy as its SASL endpoint
so Metadata discovery cannot bypass the version cap. These are real v1/v2
requests accepted by Kafka 3.6.2, not claims that 3.6.2 supports only those maxima.

Each version checks native topic ACL and public-wire delegation-token ACL CRUD,
allowed empty query results, and genuine non-superuser `bob` query/delete-preview/
delete authorization refusal. Every denied removal leaves the ACL intact. The
USER request requires v3 and fails before any ACL request under either cap.
Trace assertions require actual v1/v2 traffic for all three ACL APIs and reject
any request exceeding the advertised cap.

A separate unmodified controller proxy checks cluster ID, features and reassign
list on the actual 3.6.2 controller. Each exits nonzero with the explicit
DescribeCluster v1 capability requirement; the proxy observes only ApiVersions,
with no Metadata or mutation request. Broker administration remains available.

## Local evidence

Official archive `kafka_2.13-3.6.2.tgz` SHA512 was checked against Apache's published
checksum (which uses spaced eight-character hexadecimal groups):

```text
e5d5935df6e687898e71e583e8ea376275c6fbac2e7872e78f7c55ab2528485582362e3778678600c5368384437c1da6b3d612a748917f4b294c06ea160173ee
```

* Existing `kafka_3_integration` ignored test: passed on 3.6.2, including its
  broker protocol/admin and data-plane compatibility boundary.
  Evidence: `/tmp/controller-cross36.log`.
* New legacy ACL fixture: v1 and v2 cases and genuine old-controller capability
  rejection all passed. Evidence: `/tmp/controller-acl36-final.log`.
* Existing Kafka 4.3.1 depth management tests: 8 passed (ACL/config mutation,
  idempotency/quota/delete-records, controller error boundary, broker logger,
  features/offsets/cluster, quorum/elections, reassignment, transactions).
* Existing 4.3.1 full management tests: admin/cluster/features/quorum/transactions/
  reassign and configs/ACL/client-metrics both passed.
  Evidence for both 4.3 suites: `/tmp/controller-cross43.log`.

The 4.3 invocation intentionally filtered unrelated Share, group, performance,
verifiable and data-plane tests; this is not a claim that the whole ignored-test
matrix was rerun. Builds used the independent
`/tmp/kafka-controller-followup-target` directory and Linux non-musl target.
