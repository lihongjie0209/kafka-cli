# Native dump-log key/value decoder scope

The inventory was checked against Apache Kafka commit
`89ccd6a1260130e1a5ea83a0aa98a7d397482ace`,
`tools/tools-api/src/main/java/org/apache/kafka/tools/api/`, and the actual
Kafka 4.3.1 tools-api jar. Those classes implement `Decoder`; ordinary client
`Deserializer` classes are a different interface.

| Official current class | Official Kafka 3.6 class | Native operation |
|---|---|---|
| `org.apache.kafka.tools.api.StringDecoder` | `kafka.serializer.StringDecoder` | UTF-8 with Java replacement semantics |
| `org.apache.kafka.tools.api.IntegerDecoder` | `kafka.serializer.IntegerDecoder` | First four bytes, signed big-endian int32 |
| `org.apache.kafka.tools.api.LongDecoder` | `kafka.serializer.LongDecoder` | First eight bytes, signed big-endian int64 |
| `org.apache.kafka.tools.api.DefaultDecoder` | `kafka.serializer.DefaultDecoder` | Preserve and display raw signed bytes |

There is no official `ByteArrayDecoder` in this inventory: `DefaultDecoder`
returns a byte array. Native aliases are `string`, `int`/`integer`, `long`,
`bytes`/`bytearray`, and the four unqualified decoder names. The existing
`org.apache.kafka.common.serialization.StringDeserializer` alias is retained
as a native extension; it is not claimed to implement the official dump tool's
Decoder interface. Arbitrary classes, even a custom namespace ending in
`.StringDecoder`, are rejected; nothing loads Java bytecode.

Integers accept trailing bytes as the official ByteBuffer readers do. Short
nonnull fields return a bounded error without panic; null fields remain null,
and an empty string/byte array remains empty. The selectors apply independently
to key/value and to magic0/1/2 including compressed records; dedicated coordinator
decoders and control records keep their existing interpretation.

The native tool retains its explicit `key: null` / `payload: null` display;
the original printer omits absent fields (and emits only a blank line when both
are absent). Oracle comparisons normalize that existing output difference,
while checking that neither decoder is called on absent fields.

The original raw byte array's text is a nondeterministic JVM object identity
such as `[B@...`. Native output deliberately uses deterministic signed decimal
arrays, for example `[0, 127, -128, -1]`. Test comparisons check actual bytes
against the official `DefaultDecoder`, not its object identity. No Java-only
array identity or arbitrary plugin support is claimed.

Java and Python in the oracle are test-only. Product decoding runs in the Rust
binary, including when PATH is empty. No consumer/acknowledgement, authentication,
vendor, CI, release or global capability-report change belongs to this task.

## Reproduction and finite evidence

```sh
python3 tests/fixtures/verify_builtin_decoders.py \
  --binary /path/to/newly-built/kafka \
  --kafka-home /path/to/kafka_2.13-4.3.1 \
  --legacy-home /path/to/kafka_2.13-3.6.2 \
  --keep --export-corpus /path/to/temporary/corpus.json

CARGO_TARGET_DIR=/path/to/isolated/target cargo test --locked --features bundled \
  --test dump_builtin_decoders --test dump_help --test decoder_versions \
  --test legacy_dump --test offline_tools
```

`BuiltinDecoderOracle.java` uses the four actual 4.3.1 tools-api classes and
official magic2 writers for none/gzip/Snappy/LZ4/Zstd. The separate
`BuiltinDecoderLegacyOracle.java` uses actual 3.6.2 `kafka.serializer` classes
and magic0/1 none/gzip/Snappy/LZ4 writers. Each normal/short input is also passed
to the corresponding unmodified original DumpLogSegments. Short input failures
are checked on both sides without requiring identical exception text.

The generated corpus has 69 magic2 cases plus eight legacy compressed cases
(four records each), with signed extrema, mixed key/value types, extra tail
bytes, null/empty fields, short numeric inputs and representative valid/malformed
UTF-8 including encoded surrogates. This is finite byte/field coverage, not
exhaustive fuzzing or all possible UTF-8 inputs. The corpus records official jar
basenames and SHA256 values, not local paths. The generated Kafka fixtures retain
the Apache-2.0 provenance described in `README.offline.md` and `NOTICE.offline`.

The local official differential completed all 77 cases successfully on
2026-12-12; log basename `kafka-builtin-decoder-final.log`, evidence directory
basename `kafka-builtin-decoder-q4sm4ptv`. The log records the freshly built Rust
binary SHA256. `tests/dump_builtin_decoders.rs` replays the frozen official bytes
and fields through the current Rust binary with an empty PATH, with and without
record metadata; it also checks native aliases and custom-class rejection.
Native null/raw-array display differences above are deliberately retained.
No broker startup, remote CI, full-version matrix, musl build or release result
is inferred from this offline decoder acceptance.
