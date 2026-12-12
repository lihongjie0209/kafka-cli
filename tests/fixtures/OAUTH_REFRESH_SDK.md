# OAuth refresh scheduling evidence

This is a separate SDK refresh regression, not assertion/broker coverage and
not a replacement for the 104-case static/client-secret baseline.

Before the scheduling change, the first five public-API tests report 3 pass /
2 fail in `/tmp/kafka-oauth-refresh-before.log`. Starting the task before the
first cache fill fails to recalculate the original 300-second timer; a token
inside the 30-second skew window causes an unbounded immediate refresh loop.

The narrow `vendor/krafka/src/auth/oauthbearer.rs` change registers Notify before
reading cache state, wakes after cache replacement, waits at least one second,
and rechecks freshness after acquiring refresh serialization. Cache RwLock
guards end before the provider await. The public API and connection-pool/GSS
sources are unchanged.

`tests/oauth_refresh_sdk.rs` now has six bounded, real-clock tests:

1. Initial cache fill wakes a previously sleeping task and recomputes expiry.
2. Short token lifetime cannot trigger a busy refresh loop.
3. Aborting in-flight refresh drops the provider future and unlocks subsequent
   refreshes.
4. Aborting a sleeping task leaves no later timer callback.
5. A failed refresh returns failure rather than serving the stale credential.
6. Actual `ConnectionPool::close_all` stops its timer and releases provider
   ownership, including when idle eviction is disabled.

Native and bundled each pass all six. Their frozen test binaries each pass
three additional sequential repeats (36 repeated case executions):

| Build | Frozen test binary SHA-256 |
| --- | --- |
| Native | `637f4a46f13648c2e4b84742923062bb7e7d6e7d24c7da9c40ead3c8c3a79dc5` |
| Bundled | `ff6ff1661e99a69ea5cddb394729cad282fc69682e615eaa757eaf38730404db` |

Logs: `/tmp/kafka-oauth-refresh-{native,bundled}-final.log` and
`/tmp/kafka-oauth-refresh-repeat.log`. These tests use mock providers without
HTTP/Kafka traffic; real HTTP cleanup/cancellation has its own dedicated
transport integration evidence.

The added `oauth_provider_sdk` native background-timer test uses an owned
dynamic local socket and a 1.5-second credential. Without any application poll
or metadata operation it observes another callback at least one second after
the first; both builds pass in about two seconds. Logs:
`/tmp/kafka-oauth-{native,bundled}-background-timer-final.log`.
This proves native scheduled callback dispatch, not broker authentication or
server-forced reauthentication. Those are separate final N04 broker checks.

The SDK task can cancel an asynchronous provider future. Root blocking adapters
signal cancellation while retaining worker inputs until native work returns;
no immediate cancellation guarantee is made for arbitrary third-party blocking
provider code. No dependency, environment, global provider or public getter
semantics change is involved.
