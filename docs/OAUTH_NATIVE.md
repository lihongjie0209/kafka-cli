# Native OAuth provider integration

This increment shares configured OAuth credentials between librdkafka clients
and the Rust protocol client. The configured provider has its own native opaque
owner; the existing ClientContext opaque and explicit SDK configuration getters
keep their original meanings. Admin/producer/consumer refresh runs on the native
SASL background queue, without application polling. Rust protocol requests use a
blocking-worker adapter whose dropped future cancels its HTTP transfer.

Use `security.protocol=SASL_SSL` (or explicitly SASL_PLAINTEXT) and
`sasl.mechanism=OAUTHBEARER`. Choose exactly one token source:

| Source | Settings |
| --- | --- |
| Static JWT | `sasl.oauthbearer.token` |
| Reloaded JWT file | `sasl.oauthbearer.token.file` |
| Local file endpoint | `sasl.oauthbearer.token.endpoint.url=file:///absolute/path` |
| HTTP(S) client credentials | `sasl.oauthbearer.token.endpoint.url`, `sasl.oauthbearer.client.id`, `sasl.oauthbearer.client.secret` |

The longer Java client credential names
`sasl.oauthbearer.client.credentials.client.id` and
`sasl.oauthbearer.client.credentials.client.secret` are equivalent aliases.
Equal duplicate aliases are accepted; conflicting aliases return a safe error.
Raw HTTP Basic is the Kafka-compatible default. Set
`sasl.oauthbearer.header.urlencode=true` for encoded Basic, or use the CLI's
`sasl.oauthbearer.credentials.location=post` for form-body credentials.
`sasl.oauthbearer.scope` is optional. Login connect/read budgets are controlled by
`sasl.login.connect.timeout.ms` and `sasl.login.read.timeout.ms`, bounded to
1..300000 ms, defaulting to 10000/30000 ms.

Issuer TLS settings have a separate `sasl.oauthbearer.ssl.` prefix: CA PEM/file
or JKS/JCEKS/PKCS12 truststore, and certificate/key PEM/file or an identity
keystore. Common TLS conversion supplies memory buffers; no plaintext private-key
file is generated at runtime. These settings do not borrow the broker TLS
identity. HTTP with issuer TLS settings is rejected. HTTPS verifies peer and
hostname, does not follow redirects or inherit proxy environment configuration.
Native resolver and opaque-copy boundaries are documented in HTTP transport
source and dedicated tests.

Static/file JWTs require a future integer `exp` and nonempty `sub`; the client
only extracts metadata. It does not replace broker signature/issuer/audience
verification. File contents are bounded to 1 MiB and read on refresh. HTTP JWT
expiry is capped by an optional server `expires_in`; opaque access tokens require
an explicit positive server expiry and a configured client ID for native
principal metadata. This metadata is not authorization proof; the broker still
validates the bearer. Checked arithmetic rejects overflow.
Secret owned buffers are cleared when released. Explicit public SDK getters and
caller-created copies remain caller-owned; arbitrary external provider panic
hooks and logging are outside the SDK's diagnostic guarantee.

## Native assertions and JWT bearer

The finite built-in retriever names are accepted through
`sasl.oauthbearer.jwt.retriever.class`: the full Kafka package names of
`DefaultJwtRetriever`, `FileJwtRetriever`, `ClientCredentialsJwtRetriever` and
`JwtBearerJwtRetriever`. They select native implementations, never Java class
loading. Unknown classes and conflicting explicit grant/retriever selections
return a safe configuration error.

For HTTP client credentials, `sasl.oauthbearer.assertion.file` selects a reloaded
pre-signed JWT. It takes precedence over local signing settings, matching the
official 4.4 factory. Otherwise `sasl.oauthbearer.assertion.claim.iss` selects
local signing. Configure exactly one `.assertion.private.key.file` or the native
`.assertion.private.key.pem` input; `.assertion.private.key.passphrase` decrypts
encrypted PEM without an interactive password callback or helper executable.
Files and inline inputs are bounded to 1 MiB.

`.assertion.algorithm` defaults to RS256. Kafka 4.4's built-in Java signer covers
RS256/ES256. Native extensions use existing OpenSSL for RS384/512, PS256/384/512,
ES384/512 and EdDSA with Ed25519/Ed448. RSA requires 2048..16384 bits, ECDSA uses
the corresponding P-256/P-384/P-521 named curve, and restricted RSA-PSS keys keep
their native restrictions. No cryptographic signing primitive is implemented
locally. Algorithm/key mismatches return failure rather than falling back.

Optional `.assertion.claim.aud`, `.iss` and `.sub` supply claims. Template JSON
contains `header` and/or `payload` objects; `.assertion.template.file` and the
native C spelling `.assertion.jwt.template.file` are equivalent path aliases.
The order is configured claims, file template, then dynamic values:
`alg`/`typ` and `iat`/`exp`/`nbf`, plus `jti` when enabled. Duration settings
`.assertion.claim.exp.seconds` and `.nbf.seconds` default to 300/60 and are
bounded to nonnegative Java integers; arithmetic is checked. Setting
`.assertion.claim.jti.include=true` produces a fresh UUID. Files, keys and
templates reload on each retrieval, allowing rotation without a process helper.

`JwtBearerJwtRetriever` (or explicit native
`sasl.oauthbearer.grant.type=urn:ietf:params:oauth:grant-type:jwt-bearer`) uses
the RFC7523 assertion grant. The same assertion source supports both grant
formats. Request-local configuration copies own assertions, body and key
buffers until HTTP cleanup, including overlapping requests and errors.
Cancellation checks bracket blocking file/crypto calls; those native calls are
not claimed to be forcibly interruptible. Worker owners remain live until they
return. Unknown OAuth settings fail explicitly instead of being silently passed
as unrelated native properties.

## Evidence scope

`tests/oauth_provider_sdk.rs` exercises real C callback ownership, native
configuration duplicate/clone, failed creation cleanup, independently cancelled
clients and destroy racing an in-flight callback. The original four lifecycle
cases passed in both build modes and each frozen test binary passed ten repeats.
The added separate-provider/failure test passed in both builds. Both builds pass
32 configuration tests and the two CLI/SDK JAAS/secret-diagnostic tests. Both
build modes pass all-targets strict Clippy; the existing java-properties lifetime warning
is dependency output, not a new OAuth warning.

`tests/fixtures/verify_oauth_native.py` starts an owned Kafka 4.4 JVM with its
secure JWT validator, separate signed JWKS oracle, explicit expected issuer and
audience, dynamic ports, separate issuer PKI and a credential-output guard.
Java/Python/cryptography are test-only inputs, never runtime dependencies.

Frozen baseline broker binaries:

| Build | SHA-256 | Result |
| --- | --- | --- |
| Native | `6d1704cc9ee0325fdccffab96a7891030042c3fa1f93273d6452952b345f14bf` | 64 positive / 40 negative |
| Bundled | `9c62f51599c1dcbc502ee8a1b5bd4fc7155880676284500fca2b430da0f76a6b` | 64 positive / 40 negative |

Fixture freeze SHA-256:
`69a350fbe5b077449297e26838602efb95103e6b6e5e02602f0eb180794c262e`.
Each success covers Admin, produce, consume and Rust protocol over both SASL
transports, for static/file/file URL/Basic/encoded Basic/Post/issuer HTTPS/issuer
mTLS. Wrong JWT signature/issuer/audience/expiry are rejected on both SDK routes;
wrong client secret/issuer CA/missing issuer client certificate fail all four
operations. Negative produce/consume use an existing seeded topic.

Logs: `/tmp/kafka-oauth-{native,bundled}-basic-matrix-v2.log`. Evidence directories:
`/tmp/kafka-native-oauth-x1_qffwf` and `/tmp/kafka-native-oauth-qu8sy3zc`.
Both cleanup manifests report broker and issuer exited.
These baseline binaries precede additional file-URL percent decoding and expanded
configuration-secret classification; those changes have separate configuration
and CLI tests and are not represented as a full broker matrix of the later
source revision. The final N04 freeze follows the assertion increment.

The assertion increment and corrected real-broker refresh acceptance are
recorded in [OAUTH_REAUTH_EVIDENCE.md](../tests/fixtures/OAUTH_REAUTH_EVIDENCE.md).
It distinguishes each frozen binary's 216 positive / 136 negative CLI cases
and six Java oracle cases from the separately passing default/bundled refresh
closure. Both builds have `native-gssapi` disabled. The preserved one-second
session failures are superseded only for the fixture by five-second sessions;
JWT lifetime, zero skew and all authentication-failure assertions remain.
