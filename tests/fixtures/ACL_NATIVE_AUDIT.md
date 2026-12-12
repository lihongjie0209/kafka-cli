# Native ACL protocol audit

This is a task-specific audit, not a change to the overall compatibility report.
The implementation and ACL codecs are inside the Rust binary. Docker, Python
(dynamic test-port allocation), and the official Kafka JVM are fixture tools only.

## Fixed upstream reference

Reference commit: `89ccd6a1260130e1a5ea83a0aa98a7d397482ace`.

- [ACL operations](https://github.com/apache/kafka/blob/89ccd6a1260130e1a5ea83a0aa98a7d397482ace/clients/src/main/java/org/apache/kafka/common/acl/AclOperation.java): CreateTokens=13, DescribeTokens=14, TwoPhaseCommit=15.
- [Resource types](https://github.com/apache/kafka/blob/89ccd6a1260130e1a5ea83a0aa98a7d397482ace/clients/src/main/java/org/apache/kafka/common/resource/ResourceType.java): DelegationToken=6, User=7.
- [CreateAcls schema](https://github.com/apache/kafka/blob/89ccd6a1260130e1a5ea83a0aa98a7d397482ace/clients/src/main/resources/common/message/CreateAclsRequest.json), [DescribeAcls](https://github.com/apache/kafka/blob/89ccd6a1260130e1a5ea83a0aa98a7d397482ace/clients/src/main/resources/common/message/DescribeAclsRequest.json), [DeleteAcls](https://github.com/apache/kafka/blob/89ccd6a1260130e1a5ea83a0aa98a7d397482ace/clients/src/main/resources/common/message/DeleteAclsResponse.json): v1 resource patterns, v2 flexible encoding, v3 USER resource.
- [Supported resource/operation pairs](https://github.com/apache/kafka/blob/89ccd6a1260130e1a5ea83a0aa98a7d397482ace/server/src/main/java/org/apache/kafka/security/authorizer/AclEntry.java): USER supports CreateTokens/DescribeTokens, DelegationToken supports Describe, TransactionalId additionally supports TwoPhaseCommit.
- [AclCommand argument validation](https://github.com/apache/kafka/blob/89ccd6a1260130e1a5ea83a0aa98a7d397482ace/tools/src/main/java/org/apache/kafka/tools/AclCommand.java#L562-L564) explicitly rejects producer/consumer shortcuts combined with deny-principal/deny-host. This is expected Java compatibility, **not an implementation gap**. The CLI retains that rejection and does not add a deny-role extension.

The official [4.3.1 schema](https://github.com/apache/kafka/blob/4.3.1/clients/src/main/resources/common/message/CreateAclsRequest.json) and
[3.9.1 schema](https://github.com/apache/kafka/blob/3.9.1/clients/src/main/resources/common/message/CreateAclsRequest.json) also declare v3 USER.
USER is not described as a 4.4-exclusive feature. Explicit USER requests require
the selected API to advertise v3 before an ACL request is sent. Other operations
use the negotiated ACL API range and preserve actual server validation errors.

## Routing and security behavior

- Ordinary resources/operations use librdkafka first. New resources/operations,
  and `acls --bootstrap-controller`, use the public Kafka wire protocol.
- Read-only native results containing unrepresentable enums fall back to the
  protocol codec. Native delete preflight detects such results before mutation.
- DescribeAcls can be served by any controller and needs Cluster DESCRIBE. Its
  direct bootstrap path deliberately avoids controller DescribeCluster, which
  additionally requires Cluster ALTER. Writes discover the active controller.
- Same normalized resource/name/pattern/principal/host/operation/permission
  filters are used by both transports. Fallback receives the same bootstrap
  endpoint mode and command-config/authentication; it never changes identity or
  widens a denied filter. Nonempty native list results do not trigger another RPC.

### librdkafka 2.12 empty-result authorization bug

[rdkafka_admin.c in v2.12.1](https://github.com/confluentinc/librdkafka/blob/v2.12.1/src/rdkafka_admin.c#L5556)
reads DescribeAcls' top-level error and assigns an error string, but the parser
subsequently returns success without propagating that error. A real broker
ClusterAuthorizationException with an empty resource array therefore originally
caused native `acls list` to exit **0** and print an empty list.

The Rust CLI validates empty native list/preview/deletion-preflight results via
the public protocol, which reads the actual top-level error. Authorized empty
results still succeed with `[]`; missing DESCRIBE fails with Kafka ACL error 31.
DeleteAcls is not sent if this validation fails. Native remove preview reuses
its preflight rows rather than unconditionally querying the same filter twice.
No vendor patch or C enum fabrication is used. If the configured authentication
is unsupported by the Rust fallback, validation fails closed instead of claiming
an authorized empty result.

## Real acceptance

Run `bash scripts/test-acl.sh /absolute/path/to/kafka` with a GNU bundled binary.
The fixture allocates dynamic host ports, starts one pure controller, performs
controller ACL CRUD before any broker exists, then starts a separate broker.
Both use SASL/PLAIN and StandardAuthorizer; bob is not a superuser.

Kafka **4.3.1** acceptance covers:

- Actual broker and controller create/list/delete of USER with CreateTokens and
  DescribeTokens, token resources with Describe, and TwoPhaseCommit on a
  TransactionalId. Ordinary topic ACLs continue through the native broker path.
- Actual bob authorization refusal on list/create/delete for both endpoints.
- Authorized no-match list succeeds empty; unauthenticated identity is never
  substituted in fallback.
- bob is then allowed Cluster ALTER but explicitly denied DESCRIBE. Both preview
  and executed deletion are rejected during wire validation; the exact protected
  principal/host/operation ACL remains present after every rejected attempt.
- Controller logs contain no broker Metadata initialization requests.

Local evidence: `/tmp/acl-fixture-commit.log` (real CRUD/refusal/empty/preflight
checks, server-advertised ACL v3), `/tmp/acl-regression-commit.log` (21 ACL codec,
v3 capability gate, truncation and filter tests), `/tmp/acl-clippy-commit.log` (strict all-target/all-feature Clippy),
`/tmp/acl-regression.log` (360 library + 48 CLI + 15 offline tests). Later checks
and extended authorization scenarios are appended in subsequent independent commits.

The v3-only request rejection is also tested against a mock advertising only
DescribeAcls v2: exactly ApiVersions is observed, with no ACL or Metadata request.
These tests do not claim a complete older-server matrix or two-phase transaction
execution; ACL CRUD and operation authorization are separate capabilities.
