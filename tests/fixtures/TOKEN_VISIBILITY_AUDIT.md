# Delegation-token fixture visibility barrier

The v0.2.0 Release native and bundled jobs both returned
`RenewDelegationToken failed: DelegationTokenNotFound` immediately after a
successful create on a fresh Kafka 4.3.1 fixture. Their base authentication and
plain mTLS matrices had passed. These observations alone do not establish a
product defect: a controller mutation response is not a broker token-cache
readback assertion.

Fixture fix: `7094030bfd65b20ea045692628c82494470ab6aa` changes only
`scripts/test-token-auth.sh`. Before renew it describes with the original issuer
until the exact created token ID is present; after expire it describes until
that ID is absent. The limit is 15 seconds, each request is bounded by the
remaining time, and successful-but-not-applied reads are polled at 100ms intervals.
There is no unconditional startup delay, no mutation retry, and no retry of
`DelegationTokenNotFound`. Describe/API/JSON errors fail immediately; renew and
expire must still succeed on their original single invocation. The subsequent
expired-token login refusals remain required.

The temporary describe JSON can contain token credentials. It is created with
mode 0600, never printed, and removed by the existing fixture EXIT cleanup.
Diagnostics expose only the desired state and the number of describe attempts.
No product code, dependency, Cargo version, CI configuration, TLS verification,
or release tag was changed by this fix.

## Observed evidence

The formal v0.2.0 GNU release archive was extracted without rebuilding its
binary. That package is **bundled**, as specified by the release workflow;
GNU/glibc does not mean the default/native feature build. Its binary SHA256 is
`9205b4ae444d3410e267cce0259ff3c5dd06b6c617b82c6a9e3f32b307b92f2a`.
The independently cached default/native v0.2.0 build has SHA256
`a5e345d985d45c76e3d8096666b058c8eac4b853b4d9bb8cda64652f962202da`.

Both builds, including their token+mTLS runs, actually required **two** successful
describe requests before the created token was visible. Since the helper aborts
on describe failure or malformed JSON, this records a real successful read that
did not yet contain the token, followed by one that did. Renew then succeeded.
The patched formal-package normal run observed token absence on its first
post-expire describe. The old unmodified script also passed its local renew
attempt; the exact CI NotFound is not claimed as deterministically reproduced
locally. The observable visibility lag supports the fixture barrier without
adding a speculative product retry policy.

Helper branch checks in `/tmp/kafka-token-visibility-helper-tests.log` cover
present/absent after two reads, deadline expiry, describe failure, malformed JSON,
API-error JSON, and mode 0600. `bash -n` and `git diff --check` passed.
The frozen script SHA256 is
`5576340b9ab71e7842a93c7e97591786a8c6f22f7a39dc1feb00de248e29e747`.

Original Release failure logs:

* `/tmp/kafka-v020-release-native-failure.log`
* `/tmp/kafka-v020-release-bundled-failure.log`

## Complete frozen matrices

All four patched runs exited 0, including the unchanged single-attempt renew,
expire and expired-login refusal checks:

| Binary / mode | Positive combinations | Negative checks | Raw log |
| --- | ---: | ---: | --- |
| Formal GNU/bundled, token | 4 | 48 | `/tmp/kafka-token-visibility-native.log` |
| Default/native, token | 4 | 48 | `/tmp/kafka-token-visibility-default.log` |
| Formal GNU/bundled, token+mTLS | 2 | 40 | `/tmp/kafka-token-visibility-bundled-mtls.log` |
| Default/native, token+mTLS | 2 | 40 | `/tmp/kafka-token-visibility-native-mtls.log` |

The first log's historical `native` filename refers to a native GNU executable,
not to Cargo's default feature selection; it is the formal **bundled** release
binary. All four runs recorded `present` after two describe attempts and `absent`
after one attempt. The original-script baseline also completed 4/48 successfully:
`/tmp/kafka-token-visibility-before.log`.

Machine-readable counts, exact binary/script hashes, log locations and cleanup:
`/tmp/kafka-token-visibility-summary.json`. All fresh fixture containers were
removed (`docker ps -a` filtered by `kafka-cli-token` returned no entries), and
their temporary credential files were deleted by the fixture cleanup. Frozen
binaries and non-secret logs were retained. Existing base authentication and
plain mTLS evidence is not re-counted as a new run here; this change affects only
the token fixture's lifecycle ordering. No further cold builds or archives were
started after the disk-space constraint.

The audit does not claim arbitrary multi-broker cache linearizability, or that
all token NotFound responses are transient. Runtime remains one Rust executable;
the shell/Java/Docker fixture tools are test-only. No local musl build or release
publication was performed.
