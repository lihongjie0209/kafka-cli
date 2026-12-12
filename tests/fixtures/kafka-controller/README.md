# Controller session fixture

Run `bash scripts/test-controller.sh /absolute/path/to/kafka` on Linux/WSL with
Docker Compose and `jq`/`rg`. The fixture uses host networking and reserves ports
19193, 19293, 19393 and 19493 for controllers, plus 19592–19593 and
19692–19693 for the brokers.
Run one copy at a time. Each invocation uses its own Compose project and removes
its containers on exit; failure prints server logs.
Build the native test binary with `cargo build --locked --features bundled`
when the system librdkafka does not provide SCRAM through OpenSSL/libsasl2.
The local acceptance run used the GNU/Linux target, not musl.

The first part runs **only controller processes**. Three initial dynamic voters
and a fourth observer use Kafka 4.3.1. Tests cover controller discovery, follower
bootstrap, feature discovery and validation, config read/write, quota mutation,
the explicit absence of quota read API48, and actual voter membership changes.
The final part starts two separate brokers to verify that SCRAM-SHA-256/512
credentials created through the controller really authenticate, and that deleted
credentials fail authentication. Weak iterations and malformed credential fields
fail without printing the generated test password.
It also executes a real controller-routed partition migration from broker5 to
broker6 and confirms replicas/ISR through the authenticated broker listener.
It pauses the elected controller and requires one CLI mutation to survive the
leader change and read back its final config value. For cancellation it stops
broker6, observes an active reassignment, cancels it, and verifies replicas/ISR
return to broker5. It then unregisters the fenced broker and checks the broker
set before and after, including fenced brokers so shutdown alone cannot pass.

Run `bash scripts/test-controller-security.sh /absolute/path/to/kafka` separately
to test controller-only SSL, SASL_PLAINTEXT and SASL_SSL listeners. SASL modes
cover PLAIN, SCRAM-SHA-256 and SCRAM-SHA-512; wrong passwords and wrong CAs fail
without printing secrets. It uses the same four controller ports, so do not run
the scripts concurrently. Each protocol mode destroys its containers before the
next mode. The broker ports stay unused throughout this security matrix.

Controller discovery uses DescribeCluster v1 with endpoint type CONTROLLER.
It never initializes an AdminClient against a controller or sends broker
Metadata requests to that listener. Older endpoints that do not advertise v1
fail explicitly, with no Metadata fallback (also covered by a mock wire test).
Each controller request shares one retry deadline across attempts from
`--timeout-ms`, with each
attempt limited to two seconds and a 100 ms retry backoff. Seeds are tried
concurrently; network failures and structured controller/leader errors trigger
rediscovery. Authentication, TLS verification, ACL and decode failures do not
retry. Connection-pool retries are disabled so they cannot bypass this policy.
Wire tests assert a request is re-encoded identically after NOT_CONTROLLER and
that failed SASL/TLS authentication opens exactly one connection.

Protocol boundaries:

| Action | Controller path |
|---|---|
| metadata-quorum describe/add/remove | Direct controller APIs, dynamic-voter fixture verified |
| features describe/update | ApiVersions / UpdateFeatures; named node means controller node |
| cluster id/endpoints/api-versions/unregister | DescribeCluster / ApiVersions / UnregisterBroker; unregister verified against a real fenced broker |
| configs resource describe/alter | DescribeConfigs / IncrementalAlterConfigs |
| configs quota alter | AlterClientQuotas |
| configs user SCRAM alter | AlterUserScramCredentials with bounded PBKDF2 and fresh salt |
| configs named/all users describe | Attempts advertised DescribeUserScramCredentials; Kafka 4.3.1 ControllerApis rejects API50 with error -1, preserved as a real protocol failure |
| configs quota describe | API48 is not advertised by the Kafka controller; explicit Unsupported |
| reassign list/execute/cancel | Native controller APIs; real execute/cancel verified, cancel requires preserved throttles |
| reassign generate/verify, RF checks, throttle cleanup, replica log-dir moves | Requires broker data; explicit remaining gap for controller bootstrap |

DescribeCluster endpoint types must match the listener receiving the request.
A controller cannot discover broker endpoints by requesting BROKER topology.
See [KIP-919](https://cwiki.apache.org/confluence/display/KAFKA/KIP-919%3A+Allow+AdminClient+to+Talk+Directly+with+the+KRaft+Controller+Quorum+and+add+Controller+Registration)
and [KIP-1073](https://cwiki.apache.org/confluence/display/KAFKA/KIP-1073%3A+Return+fenced+brokers+in+DescribeCluster+response).

Real old-version controller matrices and broker-data-dependent controller actions
remain outside these fixtures. These limitations must not be recorded as
completed acceptance tests.
