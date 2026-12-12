# Native Kafka built-in console formatters

Runtime uses only the Rust binary and its native libraries. Java sources in
this directory are test oracles/producers, not runtime helpers or plugins.

Supported exact class names include modern Default/Logging/NoOp, offsets,
group/transaction/Share coordinator formatters, the three MirrorMaker
formatters and RemoteLogMetadataSerde's formatter. Legacy Kafka 3.6 Default,
Logging/NoOp and coordinator class names retain their older formatting and
property precedence. Unknown user-supplied JVM classes are rejected explicitly.

Frozen executable oracles:

| Oracle | Cases | Comparison |
| --- | ---: | --- |
| Kafka 4.4 coordinator formatters | 1,120 | JSON values, filtering and errors |
| Kafka 3.6 legacy coordinator formatters | 726 | Exact output bytes and errors |
| Kafka 4.4 MirrorMaker formatters | 380 | Exact output bytes and errors |
| Kafka 4.4 remote metadata formatter | 2,598 | Exact output bytes and errors |

Each `console_formatter_*_official_corpus.json` records the executable JAR
SHA-256 values. The Java generators use actual Kafka formatters and record
serdes. Their mutations include nulls, truncation, unsupported versions,
trailing bytes and invalid UTF-8 where applicable. Remote metadata domain
objects include all segment/delete states, optional custom metadata and
multi-epoch maps. Coordinator serde accepts trailing bytes; remote framed
serde rejects them. Offline log decoding remains strict.

`verify_console_formatters.py` exercises actual native classic and Share
consumption. NoOp's empty output is checked against committed consumption or
acknowledgement/no replay, not mistaken for proof by itself. Logging retains
the raw record message and default stdout; stderr uses a native INFO prefix,
not a JVM Log4j layout/provider. Unknown custom logging implementations are
not loaded. Malformed formatter records fail without partial stdout; the
explicit skip flag preserves consumption semantics.

Modern Default/Logging precedence is formatter file, CLI deserializer options,
then inline formatter properties. Legacy Default/Logging retains its actual
older order: file, inline properties, then CLI deserializer options. Non-default
formatters do not instantiate unrelated deserializer classes. Native JSON
output mode retains its existing structured-output precedence.

Explicit differences: JSON object member ordering is not significant; legacy
Scala map/set text has no specified iteration order, so native collection
rendering is deterministic rather than emulating Scala hash iteration. Tests
do not claim arbitrary custom JVM `toString`, constructors or class loading.

Run the frozen corpus without Java:

```sh
cargo test --locked --features bundled --lib console_formatter
```

Run the actual broker route (Java is test-only):

```sh
KAFKA_OPERATIONS_TEST_HOME=.kafka/kafka_2.13-4.4.0 \
cargo test --locked --features bundled \
  --test kafka_console_formatters_integration -- --ignored --nocapture
```

The actual Cargo ignored integration entry passed (71.89s), including binary
MirrorMaker/remote delivery, classic commits and Share acknowledgements/no
replay. Tested bundled debug binary SHA-256:
`6c305c43fd09dabce82d46e06d6005277088dca1ed4ae5c120c4ce062c7cbeda`.
Local log: `target/formatter-remote-oracle/live-final.log`. This is not a remote
CI result or a claim that an existing release contains these changes.

Final local shared-decoder regression: 459 library tests passed, 8 explicitly
ignored; all 20 selected decoder/version/legacy/help/offline integration tests
passed. This includes the expanded 2,598-case remote corpus with malformed
UTF-8. Bundled all-targets Clippy with `-D warnings`, formatting and diff checks
passed. Logs are `target/formatter-remote-oracle/regression-final.log` and
`clippy-final.log`. Ignored tests were not counted as passed.
