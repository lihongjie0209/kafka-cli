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

The public handle gives one outcome for the entire commit, not per-partition
outcomes. On a partially successful multi-broker commit the CLI conservatively
reports the batch as failed and does not claim individual successes. A richer
upstream outcome API is needed to close this remaining compatibility gap.

## Verification

```sh
CARGO_TARGET_DIR=/tmp/kafka-auth-target cargo test --locked --features bundled --lib share_completion
CARGO_TARGET_DIR=/tmp/kafka-auth-target cargo test --locked --features bundled --test kafka_share_completion_integration -- --ignored --nocapture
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
- Prefix/host/deny precedence beyond the specific real Group deny case above,
  ACL changes during rebalance, mTLS and older Kafka Share versions remain outside
  this fixture's verified scope.
