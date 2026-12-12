# Features entry: versioned catalogs and live feature levels

This evidence exercises `features`, independently of StorageTool/E10. Production
functionality remains native Rust; Python and official Java are test oracles only.
No dependencies or storage formatting defaults/guards were changed.

## Catalog boundaries

The default local query deliberately remains Kafka 4.3.1's production default,
`4.3-IV0` (metadata 30). Shared pure defaults and dependencies cover that
catalog's production release window, metadata 7–30. Storage's conservative format
boundary is unchanged. Its share default remains at most 1.

Explicit newer features queries use additions verified against actual Kafka
4.4.0 jars: `4.4-IV0/IV1/IV2` are levels 31/32/33, with share default 2. Alias
`4.4` resolves to 33. Level 34 (`4.5-IV0`) is a known **experimental** exact
query, not a production default or a production release alias; `4.5` is rejected.
The newer values are not inferred from the older jars.

Kafka 4.3.1 also knows experimental metadata 31 but gives it share default 1;
Kafka 4.4.0 gives its real 4.4 releases share default 2. These outputs are
deliberately recorded separately rather than asserted equal. Likewise official
4.4.0's implicit default is metadata 33, unlike the native pinned default 30.
Local tables describe these specific releases, not every future broker's
capabilities. Live updates continue to use the actual server response.

`verify_features_catalog.py` runs official `FeatureCommand` directly: 78 matching
mapping/dependency queries, 8 negative queries on both implementations, and
separate assertions for the catalog/default differences above. It covers all
4.3.1 production metadata levels, aliases and patch forms, newer exact levels,
all feature dependency levels, and ordered repeated read-only queries. Mutation
requests still reject duplicate feature keys. Mapping output retains the user's
release spelling; dependency output uses the canonical metadata release.
JSON rows are compared with parsed official text, not with native-generated
expected defaults. The committed corpus also runs with an empty PATH, proving
these queries have no Java/Python runtime dependency.

## Real server mutations

`verify_features_levels.py` creates its own Kafka 4.3.1 combined broker/controller
with dynamic ports and a fresh temporary data directory. No application workloads
are created. Native `streams.version` changes are checked with both native
describe and independent official Java `FeatureCommand describe`:

| Case | Confirmed result |
| --- | --- |
| Safe downgrade 1→0 | Finalized 0 |
| Upgrade 0→1 | Finalized 1 |
| Disable 1→0 | Finalized 0 |
| Restore 0→1 | Finalized 1 |
| Explicit `--unsafe` downgrade 1→0 | Finalized 0 |
| Restore after unsafe downgrade 0→1 | Finalized 1 |
| Dry-run downgrade | Succeeds, finalized levels unchanged |
| Unsupported streams level 2 | Rejected, finalized levels unchanged |
| Unknown feature | Rejected, finalized levels unchanged |
| Upgrade requesting a lower level | Rejected, finalized levels unchanged |
| Negative level | Rejected, finalized levels unchanged |
| Metadata 30→29 | Server refuses potential metadata loss; levels unchanged |

All supported feature levels, including metadata 30 / canonical `4.3-IV0`, are
checked on each readback. Epochs are recorded but are not required to stay
constant as the metadata log advances. No unsafe metadata downgrade is attempted.
This demonstrates safe feature changes on a disposable 4.3.1 server; it does not
claim all features or releases allow downgrade, or that experimental metadata is
safe for production. The unsafe case only exercises the explicit unsafe update
type for `streams.version`; it does not imply metadata loss is reversible.
Completed successful runs terminated their own broker cleanly.

## Reproduction

```sh
python3 tests/fixtures/verify_features_catalog.py \
  --binary /path/to/kafka \
  --kafka43-home /path/to/kafka-4.3.1 \
  --kafka44-home /path/to/kafka-4.4.0
python3 tests/fixtures/verify_features_levels.py \
  --binary /path/to/kafka --kafka-home /path/to/kafka-4.3.1 --keep
cargo test --locked --test features_catalog
KAFKA_FEATURES_TEST_HOME=/path/to/kafka-4.3.1 \
  cargo test --locked --test kafka_features_integration -- --ignored
```

The catalog fixture always retains a binary SHA256, raw official/native logs,
version scopes and summary. The live fixture retains logs with `--keep`, a binary
SHA256, each finalized snapshot, expected rejection output and cleanup status.

## Frozen local evidence (2026-12-12)

Product commit: `456a759c3b29ac0abdab495000f772d24107f70f` (integrated by
parent as `16953f0`). Master/style merge:
`98b11ab`; fixture/corpus commit: `21ed140cec3aab52680ebab5fd2bee4b5f127e82`.
The final binary is from that merged product tree, copied to
`/tmp/kafka-features-frozen-kafka` to avoid replacement by concurrent Cargo builds.
Its SHA256 is
`b61c876b99ac07dc0ba6bce294c0974abb4091ab45b01c2066130d4f73359ec1`.

Catalog evidence: `/tmp/kafka-features-catalog-h6yuilnw/summary.json` and raw
per-query logs in the same directory; console log
`/tmp/kafka-features-catalog-freeze.log`. This is 78 comparisons and 8 paired
negative cases, plus separately recorded historical experimental/default scope
differences. The corpus regression passed with empty PATH.

Final live evidence: `/tmp/kafka-native-operations-otoei8t6/`, console log
`/tmp/kafka-features-levels-final.log`. All 10 cases passed against the copied
binary with the same SHA256 as the catalog run. `features-levels-summary.json`
records results; `state-*.log` / `oracle-*.log` contain native and official Java
readback. `cleanup.json` confirms `passed=true`, `broker_exited=true`,
`forced_cleanup=false`; no fixture port remains occupied.

Frozen script SHA256:

* `verify_features_catalog.py`:
  `90bf642b683043c714cae51cd1747513707f0b499fc6d83da9ec3aded6e03151`
* `verify_features_levels.py`:
  `3f500a0a1725c611bd7835eb958e9a7bc97958fdd333adead98f5051b9e237ba`

### Explicit unsafe follow-up

Fixture extension `fe197dcb098feda6cf505b19652cb847f572f8f5` adds the explicit
unsafe streams downgrade and subsequent restore. The updated fixture, SHA256
`1870c3f6eaeac83f39c84fbf4cda5c4f8942106033189ae04083a4174ebdc142`,
passed all **12** cases against the same copied frozen binary above. Latest
evidence is `/tmp/kafka-native-operations-3u7_aa6c/`, console log
`/tmp/kafka-features-levels-unsafe-final.log`. `oracle-6.log` confirms streams 0
after `--unsafe`; `oracle-7.log` confirms restored streams 1. The remaining
dry-run/rejection checks still leave all finalized levels unchanged.
`cleanup.json` confirms successful graceful broker exit and released ports.
This supersedes the earlier 10-case run for explicit unsafe coverage; it adds no
claim about unsafe metadata downgrades.

Product validation: `/tmp/kafka-features-lib.log` (406 passed),
`/tmp/kafka-features-storage.log` (3 passed),
`/tmp/kafka-features-clippy.log` (`-D warnings`, success; existing upstream
java-properties dependency warning remains). Wrapper/corpus compilation and
ordinary regression: `/tmp/kafka-features-fixture-tests.log` (1 passed, real
broker wrapper intentionally ignored there; the actual fixture runs separately).
No local musl build or release publication was performed. This scope adds no
MSRV or source/binary packaging claim; final integrated delivery is parent-owned.
