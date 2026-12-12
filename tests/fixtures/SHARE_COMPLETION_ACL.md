# Share completion and ACL audit

The upstream behavior reference is
[VerifiableShareConsumer](https://github.com/apache/kafka/blob/trunk/tools/src/main/java/org/apache/kafka/tools/VerifiableShareConsumer.java),
audited on 2026-12-12. A submitted async commit is not a confirmed acknowledgement.
The native implementation previously used commit_sync for every mode.

The CLI now keeps at most eight pending batches, handles completion alongside a
pinned poll future, counts only successful unique topic/partition/offsets, and
drains callbacks before shutdown_complete on max-messages, SIGINT and poll failure.
An absolute per-commit request.timeout.ms deadline aborts and joins an unfinished
task and emits success=false with its attempted offsets. It never detaches an
unobserved commit. Failed attempts retain their count/partitions in the failure
event but contribute zero to the acknowledged total. Adjacent successful offsets
merge into ranges, including out-of-order arrivals; duplicate completions report
zero newly confirmed records.

Auto uses implicit ACCEPT and asynchronous flush/completion; Sync waits for each
commit; Async submits a background commit and continues consuming buffered data.
Auto's flush transport is explicit rather than Java's implicit piggyback path.
Requests sharing a Share session epoch are serialized in the local transport
patch; fetching a subsequent network batch may wait for acknowledgements, while
buffered poll and heartbeats can proceed. See vendor/krafka/KAFKA_CLI_PATCH.md.

The local Rust SDK patch now returns per-partition/requested-range outcomes,
preserving successes when another partition or broker fails. The CLI emits
separate success/failure callbacks, counts confirmed unique offsets only and
exits nonzero for failures; the transport restores only failed ranges. No Java,
Python or external script is needed by the distributed Rust binary.

The Kafka 4.3.1 [ShareAcknowledge response schema](https://github.com/apache/kafka/blob/4.3.1/clients/src/main/resources/common/message/ShareAcknowledgeResponse.json)
returns an error for each partition. The CLI maps each partition outcome back to
the exact requested offsets, rather than inventing offset statuses absent from
the response. The broker [SharePartition implementation](https://github.com/apache/kafka/blob/4.3.1/core/src/main/java/kafka/server/share/SharePartition.java)
rolls back the partition's state updates when acknowledgement validation fails.

## Verification

```sh
CARGO_TARGET_DIR=/tmp/kafka-auth-target cargo test --locked --features bundled --lib share_completion
CARGO_TARGET_DIR=/tmp/kafka-auth-target cargo test --locked --features bundled --test kafka_share_completion_integration -- --ignored --nocapture
CARGO_TARGET_DIR=/tmp/kafka-auth-target cargo test --locked --features bundled --test kafka_share_partial_integration -- --ignored --nocapture
```

The independent Python fixture needs Docker and Python3. It creates a Kafka 4.3.1
broker with SASL/PLAIN and a real authorizer, then routes traffic through a Kafka
frame proxy. The proxy delays a real broker acknowledgement to verify that Auto
and Async consume multiple batches before the first confirmation; Sync consumes
one. It drops acknowledgement requests to verify timeout failure and bounded
shutdown, and sends SIGINT while completions are outstanding to verify drain.
For callback failure it adds a real Group READ deny ACL after consuming and before
forwarding ShareAcknowledge. Assertions require the actual authorization error,
not merely a nonzero exit. Containers, anonymous volumes and temporary fixture
files are removed on success and failure. No global CI/report changes are needed.

Unit tests additionally exercise queue bounds, completion delivery while another
result is pending, repeated/out-of-order offsets, failures and cancellation.

The partial-result fixture uses two real brokers and three partitions assigned
to broker1/broker1/broker2. A test-only frame proxy alters one partition's range
to an unacquired offset: the real broker accepts the other partition and refuses
this one, while the second broker confirms its own partition. Auto/Sync/Async
must each report exactly two unique successes and one refusal. Proxy request
traces assert that both successful ranges are sent once and only the failed
range is retried during close. Host mappings and proxy ports are dynamic; all
containers, anonymous volumes and the dedicated Docker network are removed.

## ACL boundaries

- Covered here: Share Topic READ and Group READ refusal, and Group READ denial
  applied after a record has been fetched. No successful callback may be invented
  for these failed operations.
- Existing ACL entry/host/prefix filters remain in librdkafka Admin. The Share
  transport now propagates permanent authorization failures instead of silently
  looping; no ACL command or controller code is changed by this work.
- Remaining general ACL gaps: Kafka 4.4 user-principal resources, delegation-token
  resources, TwoPhaseCommit/CreateTokens/DescribeTokens operations unsupported by
  the current librdkafka enums, direct controller ACL bootstrap, and role shortcut
  deny combinations. They are not claimed to be implemented by these Share tests.
  These are current implementation/client interface gaps, not Kafka limitations;
  native Rust protocol fallbacks remain a possible implementation path.
- Prefix/host/deny precedence beyond the specific real Group deny case above,
  ACL changes during rebalance, mTLS and older Kafka Share versions remain outside
  this fixture's verified scope.

## Release regression: SIGINT between poll iterations

CI run `48944888577` failed in `shutdown-pending` after Auto/Sync/Async had each
consumed and confirmed eight real records. A local fresh bundled-glibc build of
master `ca52f71` reproduced the same 35-second timeout using the unchanged
completion/ACL matrix. Baseline binary SHA256:
`deaeb66efcbed80818cc538692d7a844886c9826db5b7faef5550b1a50257474`.

The added failure diagnostic confirmed `sent_signal=true`, eight records
consumed and eight successful acknowledgements, but no `shutdown_requested` or
`shutdown_complete`. Baseline log basename: `kafka-release-share-baseline.log`.
This was not an unavailable broker, failed assertion hidden by a skip, or a
Docker heap/thread exhaustion claim.

The consumer previously recreated `tokio::signal::ctrl_c()` in each `select!`.
Dropping that future between poll iterations removes its listener while the OS
signal handler stays installed; SIGINT arriving during acknowledgement/batch
processing can therefore be lost. The fix pins one signal future outside the
consume loop and reuses it in both polling and bounded-completion waits.

The fixture's event/count/unique-offset/authorization/drain assertions and
35-second deadline remain unchanged. On collection failure it now prints the
captured events, whether SIGINT was sent, and credential-redacted stderr before
raising. Product changes are confined to the verifiable Share consume loop;
authentication, controller routing, acknowledgement results and CI are unchanged.

Fixed-binary regression ran the complete real Docker/frame-proxy/ACL matrix:

```sh
CARGO_TARGET_DIR=/path/to/isolated/target cargo test --locked --features bundled \
  --test kafka_share_completion_integration -- --ignored --nocapture
```

Local result: one integration test passed in 59.90 seconds. Auto/Sync/Async each
confirmed eight records; `shutdown-pending` exited zero with two callbacks and
the required acknowledgement after `shutdown_requested`; timeout and all three
authorization failures retained their expected nonzero exit and event checks.
Log basename: `kafka-release-share-fixed-regression.log`. Tested binary SHA256:
`2f8fe9c44dd98b1be69a8f826bd664d2dec71e6894d227c5348e07ab7e2829e4`.
The fixture's named container was absent after completion. This is local Linux
glibc evidence, not a remote CI, musl or release result.
The timing/hash above identify the first passing candidate. The final lint-only
adjustment uses the equivalent single-line `std::pin::pin!` spelling instead of
the two-line Tokio pin spelling; the parent runs final combined-tree regressions.

## Partial Auto acquisition barrier

Fixture `9bfc14b` (development `166c0be`) addresses the release failure where
Auto received p1/p2, then the deliberate p1 error ended consumption before p0
was delivered. A local original-fixture baseline passed: repeated warm delivery
did not prove missing RELEASE coverage, so no product defect is claimed here.

The proxy stages genuine broker1 p0/p1 partition blocks until actual p0/p1/p2
acquisitions exist. Records, CRCs, acquired ranges and tags are copied unchanged;
p2 flows normally. The first corrupted ACK must contain both p0 and p1.
This proves mixed success/failure in one broker1 ACK plus another broker's
success; p2 may belong to an earlier independent commit, not the same cross-broker
commit. No ACK waits for the gate, which has a 10-second deadline; the original
35-second CLI deadline and all success/failure/retry assertions remain intact.

Staging binds group/member and each broker's connection/monotonic session epoch.
Reconnect/reset, premature FINAL_EPOCH, server errors or duplicate partitions
abort and clear staged blocks. Normal FINAL_EPOCH is allowed only after delivery
and cache clearance. `gate.error` must remain empty; measured p0/p1/p2 offset0
must each be delivered exactly once. Bounded gate/request proofs are written
even on failure and failed temporary directories are retained.

The final guarded fixture passed two complete real-broker runs, each covering
Sync/Async/Auto: `kafka-v020-partial-gate-run2.log` and
`kafka-v020-partial-gate-run3.log`; evidence directory basenames
`share-partial-vc8lc7cv` and `share-partial-tmfkh9pp`. Every mode retained p0/p2
request count1, p1 count2 (failed-only close retry), unchanged raw-block SHA256,
empty cache/no gate error, and cleaned-up containers/network. Six synthetic
gate tests also passed; they are separate from the real integration evidence.
Both runs reused frozen binary SHA256
`a3b30aa02fd843ebc97a5d40c368b27394f413c05578e9d1f9fac94c9b05acf4`.
No product/CI/tag change, cold rebuild, musl build or release is claimed here.
