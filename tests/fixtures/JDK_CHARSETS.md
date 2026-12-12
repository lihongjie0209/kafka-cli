# Native JDK built-in charset facts and acceptance

`src/jdk_charsets.json` is generated exclusively with public Java Charset APIs,
using Temurin OpenJDK **21.0.11+10-LTS**. It records all 173 canonical names,
their public aliases, and the 256 decoded UTF-16 values for each of the 104
single-byte encodings. These are generated mapping facts, not copied JDK
implementation source. Generator and native implementation are Apache-2.0;
the generator carries an SPDX notice. No JVM/provider is invoked by runtime.

Regenerate using that JDK (no Kafka dependency for generation):

```sh
java -Xmx128m -XX:ActiveProcessorCount=2 \
  tests/fixtures/GenerateJdkCharsets.java > src/jdk_charsets.json
```

Frozen catalog SHA-256:
`84472b0ca95c42f4d8608601bd5b9cafb7aa41e3396180cfcf65e71642656e70`.
The generator refuses to call a variable-width decoder a single-byte table.
The JSON catalog alone does not establish native support for every recorded
charset: the `kind` field separates the remaining implementations.

The first native increment implements the 104 single-byte tables (including
IBM/EBCDIC, DOS code pages, Windows, Mac and ISO variants), all five UTF32 names,
and CESU-8. It also routes all built-in Unicode aliases through the existing
Java-compatible UTF8/UTF16 decoders and adds `x-UTF-16LE-BOM`, including both BOM
orders and default little-endian behavior. There are 115 native canonical
charsets in this increment. It accepts official aliases without loading Java classes.
UTF32 preserves Java's BOM behavior, invalid/truncated-unit replacement and
surrogate-unit behavior before final UTF-8 serialization. CESU-8 recognizes
surrogate triples and rejects four-byte UTF-8 sequences with Java-compatible
malformed-input consumption. Arbitrary third-party CharsetProvider code is a
separate JVM extension, outside this finite JDK catalog.

Actual unmodified Kafka 4.4.0 `StringDeserializer` acceptance:

```sh
# KAFKA_OPERATIONS_TEST_HOME points to the official unpacked Kafka distribution.
CARGO_BUILD_JOBS=2 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 \
CARGO_TARGET_DIR=target/native-completion-offline \
cargo test --locked --features bundled --lib console_deserializer::charset:: \
  -- --include-ignored --nocapture
```

Executed first-increment result: **112,104 cases, zero differences**, across
115 native canonical charsets and their aliases. Cases include every single
byte, all 65,536 two-byte CESU-8 inputs, surrogate sequences, UTF32 codepoint/BOM
boundaries, truncation and deterministic malformed/random byte arrays.
The ignored test runs the real Kafka class; expected outputs are not derived
from the frozen native tables. A non-ignored test keeps representative native
regressions available without Java. This does not claim all 173 decoders are
finished or equivalence with all JDK releases. Multibyte/stateful/ISCII/detection
work continues separately; existing encoding_rs paths remain during that work.

First-increment checks: all eight console-deserializer tests passed, including
the pre-existing 515-case official class oracle and the new 112,104-case charset
oracle. `cargo clippy --locked --features bundled --all-targets -- -D warnings`
and `cargo fmt --check` both exited 0. These are local results, not remote CI.
