# Native metadata shell: implementation and evidence

Runtime implementation is Rust: `metadata_shell.rs` reads and validates binary
record batches, reuses the offline metadata/control schemas, replays an image,
and implements `ls`, `cat`, `tree`, `find`, `pwd`, `cd`, `help`, `history`,
`man`, and `exit`.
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
* `metadata_shell_man_official_corpus.json`: 12 exact official handler outputs
  covering all ten command manuals, unknown-command diagnostics and full help.
* `metadata_shell_terminal_official_corpus.json`: 14 actions from an actual
  official JLine shell on a real PTY. Native/JVM live comparisons cover history,
  duplicate suppression, recall, left/delete/home/end editing, Tab completion,
  ideographic whitespace and emoji deletion, Ctrl-C and history after interrupt.
  Both normal exit and a separate Ctrl-D session restore all four termios flag
  groups. Native children run with PATH/JAVA_HOME/PYTHONHOME empty. These are
  observed interactions, not a claim about every terminal/keymap/widget.

Initial core acceptance after parent CLI dispatch integration used a fresh binary in the worktree's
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

The extended native binary SHA-256 was
`c32603b7ed58eb325da86913e0c0057b21d3267126d77d238a263222913eca16`.
Twelve module tests and six full CLI tests passed. Actual JVM/native PTY tests
passed, as did the separate default-quota fixture. Logs are
`shell-extended-{tests,cli-final}.log`, `shell-terminal-final.log`, and
`shell-default-quota-native.log` under the same evidence directory. Strict
linting after the final parent merge is recorded separately; these numbers do
not claim a global regression or remote CI result.

Final parent-merge validation passed the same 18 tests, strict targeted clippy
(`--locked --features bundled --lib --test metadata_shell --test metadata_shell_cli
-- -D warnings`) and rustfmt checks. Final binary SHA-256:
`a45b0487af9efad5956817c77d0741e5f0473930d7dd5de0d79d2f1a66c2595b`.
Actual JVM/native PTY/exit/EOF, default-quota fixture and native `--node`/`--path`
queries were rerun against that binary. Logs use the `shell-final-` prefix in the same evidence
directory. These scoped checks are not a full-workspace or remote CI claim.

## History, native editing and read-only operation

Session history follows the measured JLine defaults: leading-space commands
are not stored, ASCII Java `trim()` is applied, consecutive duplicates are
suppressed, the current history command is included, and indices remain
monotonic as the 500-entry memory window rotates. Negative history counts show
zero entries. The 500-entry boundary has a native regression; the PTY corpus
verifies the common interactive behavior with the actual official shell.

The POSIX editor is implemented with an owned `/dev/tty` descriptor and an RAII
termios guard. It supports command/path completion, history up/down, cursor
left/right/home/end, delete/backspace, Ctrl-A/E/U/K/W, Ctrl-C/D and bracketed
paste. UTF-8 character boundaries and display columns use native Unicode width
handling. Piped sessions retain plain command-stream I/O. No JLine runtime,
Java history process, or shell subprocess participates in production editing.

Snapshot APIs open input files read-only and keep history/cwd only in memory.
A full CLI test uses a 0444 snapshot in a 0555 directory and checks unchanged
bytes, modes and directory entries. The default-quota live fixture also checks
the file set and snapshot bytes around every native query. It creates no lock,
history, metadata image, or residual file. Fixture-generated Java/classes/logs
are test assets rather than product writes.

## Default quota paths: native addressable extension

The actual 4.4 image-node probe produces two empty child names and an alias
`clientId(app)` with missing children for null-only/mixed-default entities.
Actual official CLI `tree` exits **0**, prints those empty/alias nodes and drops
their three quota values; ordinary/literal-name values remain visible. This
allowed official exit0 is preserved as oracle evidence, not reclassified as an
error or claimed as full data readback.

Native paths preserve Kafka's component order, `clientId(...)`/`ip(...)`/`user(...)`
wrappers and backslash/parenthesis escaping. Null components are represented as
`<default>`; a literal name `<default>` receives a leading escaped backslash.
For example, the default user is `user(<default>)`, the literal user is
`user(\<default>)`, and the mixed entity is `clientId(app)_user(<default>)`.
This preserves five distinct entities and permits direct `cat`/`tree` queries
without silently merging or dropping defaults. It is an explicit native repair
of the official naming defect, not an assertion of identical Java paths.

`metadata_shell_default_quota_native_extension.json` contains actual official
generated snapshot bytes, the executed official naming/CLI probes, and clearly
marked **source-derived native-extension expectations**. The independent live
fixture regenerates bytes with official classes and reads back 100/200/300/400/
1000 through native paths with no snapshot/parent-directory writes.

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
python3 -B tests/fixtures/verify_metadata_shell_terminal.py \
  --kafka-home KAFKA_HOME --binary TARGET/debug/kafka
python3 -B tests/fixtures/verify_metadata_shell_default_quota.py \
  --kafka-home KAFKA_HOME --binary TARGET/debug/kafka --keep
```

`MetadataShellCommandsOracle` takes one command per argument; use the exact
command array in the interactive corpus, `help`, or `man COMMAND` to regenerate
the Apache-2.0 help assets. `--history-options` reports the actual JLine defaults.

## Bounds and remaining verification

The reader bounds snapshot files at 512 MiB and serialized batches at 64 MiB;
shared codec decompression is bounded at 64 MiB for Xerial Snappy and 128 MiB
for the vendored gzip/raw Snappy/LZ4/Zstd decoder. Input lines and path depth
are bounded. Malformed, unknown-version and incomplete snapshots return errors;
they are not rendered as successful partial images. This is stricter than
official SnapshotFileReader paths which log and skip some malformed records.
The 4.4 presentation and tested quota values are verified over the recorded
corpora, not every historical schema/version/float combination. No full-version,
full-terminal or full-topology compatibility claim is made. Arbitrary third-party
JVM widget/class execution remains outside this native shell; native history,
manuals, editing and default quota inspection are implemented rather than
excluded on account of JLine or Java API availability.

The parent integrated the `Command::MetadataShell` offline dispatch and
exhaustive local-only arm in `6db5b70`, preserving the separate consumer regex
changes. This worktree did not edit the protected commands module.
