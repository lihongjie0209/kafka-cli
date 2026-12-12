# Existing Share offset extensions on Kafka 4.4

This builds on the separate [4.3 state/delivery fixture](SHARE_GROUP_OFFSETS.md),
using the SHA512-verified official 4.4.0 distribution documented in
[the topology audit](STREAMS_TOPOLOGY_V1.md). The actual 4.4 original tool's help
advertises exact/current/CSV/export targets that its actual 4.3.1 executable
does not. Those existing Rust flags are tested here without new CLI features.

```sh
PYTHONDONTWRITEBYTECODE=1 python3 tests/fixtures/verify_share_group_offsets.py \
  --binary /path/to/kafka --kafka-home /path/to/kafka_2.13-4.4.0 --extended --keep

KAFKA_OPERATIONS_TEST_HOME=/path/to/kafka_2.13-4.4.0 \
  cargo test --locked --features bundled --test kafka_share_extended_integration \
  -- --ignored --nocapture
```

`--extended` selects the additional successful-target matrix rather than
repeating all four 4.3 strategy pairs. Initial actual Share consumption, active
earliest-reset/delete refusal, acknowledged-record no-redelivery and final
replay/deletion boundaries still establish the fresh broker's real state.
All tools use dynamic dedicated resources. Python/Java are tests only.

## Additional state and transfer checks

* From actual inactive start offset 5, native/original exact=4, low/high exact
  clamping=2/8, current=5, CSV=4 and high CSV clamping=8. Every dry-run preserves
  the full offset/topic state, every execute has exact offset readback.
* Native and original `--export --to-current --dry-run` contain exactly the
  current topic/partition/offset. Each export leaves state unchanged and is
  imported with the *other* implementation, verifying cross-tool roundtrip.
* Invalid numeric CSV offsets fail without any offset/topic mutation; original
  error output is checked independently of its exit-zero behavior. Missing
  offset columns are an explicit safety difference: native refuses without
  mutation; original defaults the missing offset to 0, clamps to earliest=2
  and commits. The fixture reads back both outcomes rather than claiming both
  reject, and does not weaken existing native validation.
* A real native Classic consumer consumes/commits through offset 8. Its actual
  generic-group `--to-current --dry-run --export` yields the CSV, rather than
  constructing a fictitious source-group commit.
* Two initially absent Share groups are initialized from that exported CSV,
  once with native and once with original 4.4 `--from-file`. Dry-run leaves the
  group set/topics unchanged. Execute reads back start offset 8; actual Share
  consumption sees only the new record at offset 8, and none of the old 2..7
  records. This is the existing `--reset-offsets --from-file` initialization
  workflow; no `--init` product option is invented.

This does not claim 4.3 original CSV support, all service versions, multi-topic
partial-error atomicity, authorization matrices or coordinator failover. Native
and original parsing/exit differences remain explicit. No auth/storage/perf/
date/CLI/global CI report is changed.

## Local acceptance (Linux glibc, 2026-12-12)

`/tmp/controller-share-4.4-extended.log`, retained directory
`/tmp/kafka-native-operations-vsdhjf2t`, records all six additional native/original
strategy pairs and cross-export/import success. That development iteration
stopped at a fixture assumption that original missing-offset CSV must reject;
the explicit safety differential above corrects that assumption. It is not a
product defect or a full-fixture pass claim.

Final targeted run used `--extended --only-boundaries` to avoid repeating the
already-passed six successful pairs. It exited zero:
`/tmp/controller-share-4.4-boundaries.log`, retained directory
`/tmp/kafka-native-operations-du3t7iip`. All active/refusal/read-only export,
malformed-numeric refusal, missing-offset safety difference, real replay/no
replay, deletion readback and both absent-group initialization cases passed.
`classic-source-commits.log`, `classic-source-export.log`, `classic-commits.csv`
and distinct `initialize-False-*`/`initialize-True-*` logs retain the complete
source-commit -> CSV -> preview -> actual state -> actual first-delivery chain.

Cleanup reports `passed: true`, `broker_exited: true`, `forced_cleanup: false`
and `process_reaped: true`; synchronous finite consumers/oracles were reaped
by their subprocess calls. Strict all-feature/all-target clippy passed in
`/tmp/controller-share-4.4-clippy.log`; Python syntax, rustfmt and diff checks
passed. No product changes were needed. Coordinator/KIP-848/authorization/full
version matrices remain explicitly out of this scoped acceptance, not a new
implementation queue. The independent wrapper is
`tests/kafka_share_extended_integration.rs`; global CI integration belongs to
the parent agent.
