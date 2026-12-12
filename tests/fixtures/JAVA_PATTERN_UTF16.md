# Native Java Pattern UTF-16 acceptance

Runtime matching, splitting, capture offsets and header parsing are Rust. Java
is used only as a development/test oracle. No Java classes are loaded at runtime.

Executed against Temurin OpenJDK 21.0.11+10 and the unmodified Apache Kafka
4.4.0 distribution:

- Original 1,392 Pattern matching/split cases, including all six original emoji
  zero-width split failures: passed.
- Additional 8,004 public Pattern/Matcher cases: passed. The matrix covers 58
  patterns, 23 valid/raw-surrogate inputs and six limits (0, -1, 1, 2, 3, -2).
  It compares matches, raw UTF-16 split pieces, find offsets, numbered capture
  positions and final Java UTF-8 bytes. Cases include empty/zero-width patterns,
  lookahead/lookbehind, supplementary literals and escapes, standalone
  surrogates, Unicode categories/blocks, backreferences and malformed escapes.
- Actual Kafka LineMessageReader: 281 header cases passed, comparing serialized
  keys/values and failures. Literal key separators and null markers are checked
  on raw UTF-16 pieces before Java-compatible UTF-8 replacement. In particular,
  a split surrogate is not confused with a literal `?` null marker or separator.

Reproduce (Java/javac on PATH, KAFKA_HOME is an official unpacked distribution):

```sh
CARGO_BUILD_JOBS=2 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 \
CARGO_TARGET_DIR=target/native-completion-offline \
cargo test --locked --features bundled --lib java_pattern:: -- --include-ignored --nocapture
```

The Java fixtures invoke public JDK APIs and the actual Kafka reader; these are
executed oracles, not source-derived expected JSON. OpenJDK Pattern.java's
Start/StartS and Behind/BehindS behavior informed the Rust implementation;
no OpenJDK runtime implementation source was copied. Existing vendored
MIT/Apache-2.0 licenses remain in place. Checked APIs report budget exhaustion
as an error. Legacy unchecked scalar APIs retain their prior offset contract.
This finite matrix does not establish equivalence for every regex/JDK version.
