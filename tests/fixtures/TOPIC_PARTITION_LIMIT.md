# Topic partition-limit pagination and wire acceptance

## Current native pagination

The native follow-up supersedes the temporary guard below. Only an explicit
`--partition-size-limit-per-response` routes to the in-process Rust protocol
path; ordinary describe stays on librdkafka. API75 negotiates only supported
v0, writes the requested ResponsePartitionLimit on every page, follows every
NextCursor until null, and merges complete topic/partition results. It does not
use the SDK convenience method's hard-coded limit or partial-result behavior.

Broker discovery, metadata selection, pagination and DescribeConfigs use the
same authenticated `protocol_admin` transport and one outer CLI timeout budget.
Transport/auth/decode and topic/partition broker errors propagate normally.
No retry widens credentials or falls back to anonymous access. Non-advancing or
skipping cursors, empty nonfinal pages, duplicate partition keys, omitted topics,
topic UUID changes, incomplete indices and trailing bytes return explicit
errors instead of partial success. Decoder array allocation is bounded by the
existing SDK checked lengths/remaining response bytes.

Existing JSON columns/config values, topic UUID precedence, regex/internal
selection, if-exists, min-ISR/replica/leader filters and topic overrides remain
available. The native paginated result is sorted by topic/partition. Tests
compare complete field values after normalizing row order, since the original
default librdkafka path does not promise row ordering. This is paginated
metadata, not an atomic snapshot during concurrent cluster changes; a topic ID
change is rejected rather than merging two different topics.

Reproduce current acceptance:

```sh
python3 tests/fixtures/verify_topic_partition_limit.py --binary NATIVE_BINARY --kafka-home KAFKA_4_3_1 --legacy-kafka-home KAFKA_3_6_2 --keep
```

Or set `KAFKA_OPERATIONS_TEST_HOME` and optionally
`KAFKA_OPERATIONS_LEGACY_HOME`, then run
`cargo test --test kafka_topic_pagination_integration --locked -- --ignored --nocapture`.
Java is only the official test broker/oracle, Python only the frame proxy/test
driver; neither executes a native feature at runtime.

The real 4.3.1 fixture creates two selected topics with 3+4 partitions plus an
excluded prefix neighbor. Native limit 1 sends seven API75 v0 requests; limit 2
sends four. Actual wire limits/cursors and all returned fields match the default
native result. Original TopicCommand with limit 1 also traverses seven actual
pages. An empty-PATH native run also returns all seven partitions, proving no
Java/Python helper is launched. The native compatibility alias paginates too. UUID-over-name selection,
override/config output, positive at-min/under-min-ISR results, empty replica/
leader filters and missing-topic behavior are checked against the ordinary path.

Removing API75 or advertising future-only v1 in real broker ApiVersions causes
Unsupported without any API75 request. A separate actual Kafka 3.6.2 process
(not just a capped 4.3.1 advertisement) serves ordinary three-partition describe
but rejects explicit pagination as Unsupported, also with no API75 request.

Wire fault cases repeat a cursor, truncate a page, advertise an excessive array
length or return TopicAuthorizationFailed. Each native invocation returns its
normal error exit 1/2 without panic, kill or successful partial JSON. A 1.5-second
CLI deadline across delayed pages expires around page three instead of resetting
the budget per request. These are test-only frame faults; the authorization
case is not represented as a genuine authorizer refusal or a complete TLS/SASL
matrix. Configuration/authentication code is shared and unchanged.

Raw requests/responses, limit/cursor observations, default/native/original
outputs, binary hashes, real broker directories and cleanup proof are retained
by `--keep`. Ordinary state-machine tests supplement this real-broker evidence.
Unknown future codecs are never guessed, and missing C setters are not described
as a permanent native implementation barrier.

The final retained execution used native SHA256
`38873e394f18706e13d8d3ac98adad5013eb09a00e34c465cd261a6cd341a146`.
It passed 24 collected native cases plus the native alias and original query,
and the two actual 3.6.2 describe invocations. The delayed-page case ended in
approximately 1.53 seconds with three requests. Both brokers exited without
forced cleanup; the main proxy reported zero connections, a closed listener
and no parser errors. Four state-machine tests, 385 library tests, the ordinary
CLI input test and strict all-target Clippy/fmt checks passed.

## Historical guard baseline (`b0fa761`)

The first, independently reviewable change rejected an explicit
`--partition-size-limit-per-response` instead of silently ignoring it in the
native describe path. It returned Unsupported before connecting. Ordinary
describe remained on librdkafka, and positive integer parsing was unchanged.
That temporary guard was **not** delivery of native pagination.
The current implementation above replaces it with public API75 requests,
actual limit propagation and complete cursor traversal.

The vendored librdkafka 2.12.1 public C header/bindings expose DescribeTopics but
no response partition-limit setter. This is a limitation of that interface,
not a Kafka/Rust impossibility. The public DescribeTopicPartitions v0 codec is
already available in the Rust protocol dependency and was sufficient to build
the native follow-up without a JVM runtime.

```sh
python3 tests/fixtures/verify_topic_partition_limit.py --binary NATIVE_BINARY --kafka-home KAFKA_4_3_1 --keep
cargo test --test topic_partition_limit --locked
```

At that commit the real Kafka 4.3.1 fixture created a three-partition topic. The
native explicit limit failed clearly and the proxy saw no connection/request
from that invocation. Default native describe returned partitions 0,1,2. The original
TopicCommand with limit 1 actually sent API75 v0 requests with
ResponsePartitionLimit=1 and cursors null, partition 1, partition 2, then returns
all three partitions. This proves a real public-wire pagination baseline rather
than inferring support from a schema or CLI option alone.

Raw original requests, cursor/limit observations, both outputs, broker data,
binary fingerprint and cleanup proof were retained by `--keep`. At that commit
the ordinary guard test targeted a disconnected endpoint with a long timeout
and required the immediate capability error instead of a timeout.
Python/proxy and original Java are test-only; no runtime helper is introduced.
