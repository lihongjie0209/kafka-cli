# Native metadata shell: implementation and evidence

Runtime implementation is Rust: `metadata_shell.rs` reads and validates binary
record batches, reuses the offline metadata/control schemas, replays an image,
and implements `ls`, `cat`, `tree`, `find`, `pwd`, `cd`, `help`, and `exit`.
`--snapshot/-s FILE [COMMAND ...]` follows the official entry point. `--node`
(alias `--path`) is a native convenience for a direct tree/leaf query. Omitting
the command starts a session; terminal sessions show `>> ` and piped sessions
are undecorated. No Java class loading, Java subprocess, or Python runtime is
part of product execution.

The image contains the official `/image` node inventory (features, cluster,
topics, configs, clientQuotas, producerIds, acls, scram, delegationToken,
provenance) and `/local` product identity. Native `/local/version` identifies
this Rust package rather than claiming to be the Kafka JVM distribution.
The implementation follows Apache Kafka Apache-2.0 image/node, shell/command,
glob and MetadataBatchLoader sources inspected at
`89ccd6a1260130e1a5ea83a0aa98a7d397482ace`. The actual oracle distribution is
Kafka 4.4.0, embedded commit `1156b2752aaa28ea`; JAR SHA-256 hashes are in the
corpora. Source inspection and actual executable oracles are distinct evidence.

## Executed official oracles

* `metadata_shell_44_official_corpus.json`: 16 commands from the unmodified
  official MetadataShell against an actual Kafka 4.4 broker snapshot after Rust
  format, topic creation, produce and consume. Snapshot SHA-256 is
  `2d271ffc6b4834dc2a596f1aad27e5ac79b430a3d7f0e085aa53fbeb5ff60ed7`.
* `metadata_shell_records_official_corpus.json`: 16 official commands against
  bytes produced by official generated record classes and `BatchFileWriter`.
  The generator covers all 27 currently bundled cluster record kinds, including
  updates, removals, ACL/SCRAM/token/quota nodes, and transaction markers. This
  is an actual Java executable oracle over generated assets, not a live broker
  scenario and not merely a source-derived expected JSON object.
* `metadata_shell_batch_boundaries_official_corpus.json`: official full-image
  tree after the generator forces separate batches at transaction END/ABORT.
  This confirms normal ABORT rollback and committed state. The same-batch
  corpus separately retains the official reader's batch-dependent behavior;
  do not infer production transaction-write semantics from this read-only case.
* `metadata_shell_interactive_official_corpus.json`: official `Commands(true)`
  handlers for cwd, glob, parent paths and path errors, without JLine decoration.

After parent CLI dispatch integration, a fresh binary built in the worktree's
ignored `target/native-completion-offline`, JOBS=2, bundled feature, DEBUG0
dev/test profile. SHA-256:
`f7ed6b83671c511c57b3e6084bd7c62bf34a0b2a95e280b6d8656c68a6ffb58c`.
All 33 actual official-JAR/native-binary output comparisons passed with the
native PATH empty: 16 real broker snapshot queries, 16 generated-record queries,
and the separate batch-boundary tree. The seven module tests and three full CLI
tests also passed, including alias dispatch and malformed length/CRC/truncation
rejection. Local logs are `target/native-completion-offline/evidence/shell-core-`
`{real,records,boundaries,tests}.log`; these are local results, not a remote CI run.
The earlier aborted cache rebuild is not counted as a passing test.

## Regeneration

Use a temporary output directory, the official Kafka 4.4.0 `libs/*` classpath,
and the checked-in Java generator. Java/Python here are development tools only.

```sh
javac -proc:none -cp 'KAFKA_HOME/libs/*' -d OUTPUT_DIR \
  tests/fixtures/MetadataShellFixtures.java \
  tests/fixtures/MetadataShellCommandsOracle.java
java -Xmx128m -XX:ActiveProcessorCount=2 -cp 'OUTPUT_DIR:KAFKA_HOME/libs/*' \
  MetadataShellFixtures OUTPUT_DIR/records.checkpoint
java -Xmx128m -XX:ActiveProcessorCount=2 -cp 'OUTPUT_DIR:KAFKA_HOME/libs/*' \
  MetadataShellFixtures OUTPUT_DIR/boundaries.checkpoint --batch-boundaries
python3 -B tests/fixtures/verify_metadata_shell.py --kafka-home KAFKA_HOME \
  --snapshot SNAPSHOT --binary TARGET/debug/kafka --export-corpus OUTPUT.json \
  --snapshot-origin 'describe actual broker or generated-record origin'
# Use --only-tree for the separate batch-boundary corpus.
```

`MetadataShellCommandsOracle` takes one command per argument; use the exact
command array in the interactive corpus. The help descriptions follow Kafka's
Apache-2.0 command text, restricted to the eight implemented commands. JLine
history/man/terminal completion are outside this initial command set.

## Bounds and remaining verification

The reader bounds snapshot files at 512 MiB and serialized batches at 64 MiB;
shared codec decompression is bounded at 64 MiB for Xerial Snappy and 128 MiB
for the vendored gzip/raw Snappy/LZ4/Zstd decoder. Input lines and path depth
are bounded. Malformed, unknown-version and incomplete snapshots return errors;
they are not rendered as successful partial images. This is stricter than
official SnapshotFileReader paths which log and skip some malformed records.
The 4.4 presentation and tested finite quota values are verified only over the
record corpus, not every historical schema/version/float combination. Default
quota entities containing only null components currently return a clear error;
their official shell naming is not addressable and requires a follow-up native
representation decision. No full-version or full-topology compatibility claim
is made.

The parent integrated the `Command::MetadataShell` offline dispatch and
exhaustive local-only arm in `6db5b70`, preserving the separate consumer regex
changes. This worktree did not edit the protected commands module.
