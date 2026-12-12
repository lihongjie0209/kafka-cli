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

## Extended authorization acceptance (independent follow-up)

`/tmp/acl-extended4.log` records a zero-exit Kafka 4.3.1 run of the extended
`scripts/test-acl.sh`; its two containers and dynamically allocated ports were
released. This follow-up changes fixture/audit files only.

- Prefix WRITE grant authorizes two matching topics but refuses an unrelated
  topic. Literal topic DENY overrides prefix ALLOW without affecting the other
  matching topic; deleting that deny restores delivery.
- A deny for host `192.0.2.1` does not affect the actual loopback client; a deny
  for `127.0.0.1` overrides its allow. Removing the matching-host deny restores
  writes. MATCH ACL listing returns the prefix binding, host and permission.
- Successful delivery is followed by consuming the persisted message from the
  broker. Negative cases require an actual authorization error and reject both
  exit 0 and an external timeout.
- The original `kafka-acls.sh` alias works with controller bootstrap. Producer
  and consumer shortcut combinations with deny remain rejected with usage exit
  2, matching the fixed Java source; no deny-role extension is implemented.
- Admin creates a real token owned by a different principal. An unrelated bob
  initially cannot see it; USER DescribeTokens grant makes it visible and
  revocation hides it again. A token-resource Describe grant independently
  reveals it; matching DENY hides it, removal restores it, and revocation hides
  it again. This checks the service's filtered visibility, not a fabricated
  authorization exception for DescribeTokens.
- Creating a token on behalf of another principal fails without CreateTokens,
  succeeds with the USER grant, and fails again with explicit DENY despite the
  allow. Token responses containing HMACs stay in private temporary files and
  are never printed by the fixture.

The operations above use the Rust CLI for both ACL changes and real token or
produce/consume operations. No Java/Python feature implementation is involved.

## Batch and unknown-version follow-up (2026-12-12)

DescribeAcls has one top-level error, not per-resource error fields. Listing
several CLI resource filters issues separate requests and buffers rows until all
requests succeed; one rejected request aborts without emitting a successful
partial/empty result. Delete preview and execution still validate all exact
filters before DeleteAcls, so a failed preflight cannot start deletion.

DeleteAcls has both per-filter and per-matched-binding errors. The decoder now
has focused mixed-batch fixtures for v1/v2/v3: one rejected filter, one successful
binding, and one rejected binding retain both error messages and return nonzero.
Partial failure totals count result units (successful bindings plus failures),
rather than the number of filters, which could previously yield failed > total.
Every truncated response prefix and incorrect filter-result count is rejected.

Unknown returned resource/pattern/operation/permission enum values are explicitly
Unsupported for every supported codec version; top-level authorization failure
cannot become an empty success. The USER negotiation socket test now covers both
v1-v2-only and unknown future-only v4 servers, and observes no ACL request or
Metadata after ApiVersions. USER still requires advertised v3 support for each
ACL API. Token and operation enum introduction cannot be inferred from a Kafka
release string or ACL API version alone; these retain actual server protocol
errors when a server rejects them. No unsupported future codec is guessed.
