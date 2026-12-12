# Kafka 4.4 storage catalog and bootstrap evidence

`verify_storage_44.py` uses the unmodified Apache Kafka 4.4.0 distribution as
a development/test oracle. Production storage execution remains entirely Rust.
The frozen `storage_mapping_44_official_corpus.json` records nine exact mapping
outputs, 42 dependency outputs, and SHA-256 hashes of the oracle JARs. Regenerate:

```sh
python3 -B tests/fixtures/verify_storage_44.py \
  --binary TARGET/debug/kafka --kafka-home KAFKA_4_4_HOME \
  --export-corpus CORPUS.json --keep
python3 -B tests/fixtures/verify_storage_quorum.py \
  --binary TARGET/debug/kafka --kafka-home KAFKA_4_4_HOME \
  --release-version 4.4-IV2 --keep
```

Production metadata levels 31/32/33 correspond to 4.4-IV0/IV1/IV2. Their
release defaults include share.version=2 and streams.version=1. Read-only catalog
queries recognize experimental 34 (4.5-IV0); format rejects it by default before
creating formatted state. Explicit `unstable.feature.versions.enable=true` now
permits its native format and selects it if no version was specified; actual
reader/broker/quorum evidence is in [STORAGE_UNSTABLE_44.md](STORAGE_UNSTABLE_44.md).
The default catalog query now selects 4.4-IV2. With unstable mode disabled, the conservative
implicit format defaults remain 3.6-IV2 for static quorum and 4.0-IV3 for dynamic
quorum; select a release explicitly to format 4.4.

For each production level the fixture formats with Rust, reads the actual binary
file with the official `BatchFileReader`, compares its feature map to an official
Java format, starts the official broker, and creates/produces/consumes a topic.
Native static format retains Kafka's accepted legacy `bootstrap.checkpoint`;
official 4.4 format writes an initial metadata snapshot. This is a semantic and
startup comparison, not a claim of identical file layouts or snapshot timestamps.
The reader requires an actual checkpoint/snapshot and cannot substitute Kafka's
latest-version fallback for a missing file.

The local three-level run passed with native binary SHA-256
`8797444cc14e5cfd5a2b2988046f24302216c055fa4b24f80f6dbdbb3970f6cd`.
The fixture retains command outputs and broker logs when `--keep` is supplied;
temporary evidence paths are deliberately not frozen into the corpus.

The 4.4-IV2 multi-controller run also passed: three Rust-formatted initial
controllers agreed on voter UUIDs; a separately Rust-formatted observer joined
as voter 5, restarted and caught up, and participated in the remaining majority
after controller 1 stopped. A topic metadata commit and the official quorum
reader confirmed the resulting four-voter membership.

The earlier 4.3 oracle corpus remains historical: its implicit latest version
and then-experimental 4.4 defaults differ intentionally from the 4.4 release.
Explicit releases through 4.3 retain their previous verified outputs.

Local native regressions: `cargo test --locked --features bundled --test
storage_44 --test storage_mapping --test offline_tools` passed all 19 tests.
