# Dedicated controller delegation-token verification

Run `bash scripts/test-controller-token.sh /path/to/kafka` with both default
native and bundled binaries, or the ignored `kafka_controller_token_integration`
test. No existing controller fixture or fixed controller port is used. Two
separate Kafka 4.3.1 containers have `process.roles=controller` and
`process.roles=broker`, a private Docker network and dynamic host mappings.
Both authenticate SASL_SSL with CA and hostname verification. Their common
delegation secret and token metadata are configured normally, without a
password-user impersonating a token ID.

The fixture first proves PLAIN and ordinary SCRAM-256/512 controller logins.
A broker-authenticated issuer creates a real token. For each SCRAM mechanism:

- Native broker Admin accepts that token as a validity control.
- Direct `cluster --bootstrap-controller ... api-versions` authenticates and
  records the real API/version list, without broker Metadata discovery.
- Direct controller `cluster-id` succeeds through DescribeCluster.
- Wrong HMAC and missing tokenauth reject authentication.
- After explicit broker-driven expiry, a new controller connection rejects it.

This is two successful token combinations and six authentication negatives per
build. Timeouts fail tests; error output is checked for credential disclosure.
Only fixtures and tests are changed; no controller command implementation changes.

## Observed server scope, not an SDK limitation

The actual 4.3.1 controller listener advertises ApiVersions 0–4 and
DescribeCluster 0–2. Produce (0) and Metadata (3) are absent; the fixture asserts
that absence. A controller bootstrap address cannot act as a client data-plane
broker. Fetch (1) **is** advertised for Raft, so its presence must not be described
as proof of consumer support. Delegation-token management keys 38/39/40/41 are
also advertised; they must not be incorrectly labeled broker-only. This fixture
does not execute management APIs directly against the controller, or claim that
every advertised API is permitted in a token-authenticated session. Native
token-management command routing continues to use the broker listener.

Kafka's [ControllerServer source](https://github.com/apache/kafka/blob/4.3.1/core/src/main/scala/kafka/server/ControllerServer.scala)
constructs the token cache and its credential provider. Its existence explains
why real controller SCRAM token authentication is possible here. Older versions,
disabled token secrets/mechanisms, custom callbacks and controller token-management
authorization outcomes remain outside this fixture's executed scope.
