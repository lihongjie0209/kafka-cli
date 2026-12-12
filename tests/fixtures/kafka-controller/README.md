# Controller session fixture

Run `bash scripts/test-controller.sh /absolute/path/to/kafka` on Linux/WSL with
Docker Compose and `jq`/`rg`. The fixture uses host networking and reserves ports
19193–19493 for controllers, plus 19592–19593 and 19692–19693 for the brokers.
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

Controller discovery uses DescribeCluster v1 with endpoint type CONTROLLER.
It never initializes an AdminClient against a controller or sends broker
Metadata requests to that listener. Older endpoints that do not advertise v1
fail explicitly, with no Metadata fallback (also covered by a mock wire test).

Protocol boundaries:

| Action | Controller path |
|---|---|
| metadata-quorum describe/add/remove | Direct controller APIs, dynamic-voter fixture verified |
| features describe/update | ApiVersions / UpdateFeatures; named node means controller node |
| cluster id/endpoints/api-versions/unregister | DescribeCluster / ApiVersions / UnregisterBroker |
| configs resource describe/alter | DescribeConfigs / IncrementalAlterConfigs |
| configs quota alter | AlterClientQuotas |
| configs user SCRAM alter | AlterUserScramCredentials with bounded PBKDF2 and fresh salt |
| configs named/all users describe | Attempts advertised DescribeUserScramCredentials; Kafka 4.3.1 ControllerApis rejects API50 with error -1, preserved as a real protocol failure |
| configs quota describe | API48 is not advertised by the Kafka controller; explicit Unsupported |
| reassign list/execute/cancel | Native controller APIs; execute supports no broker-only options, cancel requires preserved throttles |
| reassign generate/verify, RF checks, throttle cleanup, replica log-dir moves | Requires broker data; explicit remaining gap for controller bootstrap |

DescribeCluster endpoint types must match the listener receiving the request.
A controller cannot discover broker endpoints by requesting BROKER topology.
See [KIP-919](https://cwiki.apache.org/confluence/display/KAFKA/KIP-919%3A+Allow+AdminClient+to+Talk+Directly+with+the+KRaft+Controller+Quorum+and+add+Controller+Registration)
and [KIP-1073](https://cwiki.apache.org/confluence/display/KAFKA/KIP-1073%3A+Return+fenced+brokers+in+DescribeCluster+response).

TLS/SASL controller-listener fixtures and broker-data-dependent controller actions
are not covered by this fixture. These limitations must not be recorded as
completed acceptance tests.
