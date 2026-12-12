# Delegation token with mandatory client certificates

Run `bash scripts/test-token-mtls.sh /path/to/kafka` for each default/native
and bundled build. The ignored `kafka_token_mtls_integration` test invokes it.
All listeners use dynamic Docker host mappings; the fixture removes its own
container, volumes, certificates and token files on exit.

Kafka 4.3.1 requires a client certificate signed by a dedicated client CA on
the SASL_SSL listener. Server CA and hostname verification remain enabled.
An authenticated issuer creates and renews a real delegation token; no ordinary
SCRAM user is created for its ID. Each of SCRAM-SHA-256 and SCRAM-SHA-512 proves:

| Credentials | Admin | Produce | Consume | Rust protocol |
| --- | --- | --- | --- | --- |
| Valid token + trusted client certificate | topic create/describe | exact record | exact record | logger config |
| Valid token + no client certificate | reject | reject | reject | reject |
| Valid token + untrusted client certificate | reject | reject | reject | reject |
| Wrong HMAC + trusted client certificate | reject | reject | reject | reject |
| Expired token + trusted client certificate | reject | reject | reject | reject |

The two wrong-certificate identities have the same subject as the valid one;
only their issuer differs. Missing tokenauth is additionally rejected by Admin
and protocol; token sessions cannot create/describe tokens, asserting the actual
`DelegationTokenRequestNotAllowed` response. Total: two successful combinations,
40 negative checks per build. Timeout and credential disclosure fail the test.
The normal token fixture without `--mtls` retains its four/48 matrix.

This adds fixture coverage only: runtime remains the existing single Rust binary,
using in-process librdkafka and krafka. It introduces no runtime helper or relaxed
certificate validation.
