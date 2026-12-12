# java_regex 0.1.0

Source: crates.io `java_regex` 0.1.0, upstream repository in Cargo.toml.
MIT/Apache-2.0 license texts and referenced documentation are retained.
Upstream examples/dev-only dependency graphs are not part of this runtime vendor.

The CLI needs errors, not silently incomplete results, when the native engine
hits its existing step/depth limits. The additive checked APIs report those
limits and preserve the original public API. Runtime code must use checked
matching/splitting. Rebase this minimal change when upgrading; run the independent
Java oracle and resource-limit regressions. Upstream's compatibility claims are
not a substitute for this project's executed acceptance evidence.

The checked APIs now operate on UTF-16 units. `try_find` returns Java unit
offsets; `try_split_utf16` retains raw pieces, including surrogate halves, for
literal separator/null-marker comparisons before serialization. Conversion to
UTF-8 uses Java's ASCII `?` replacement for each unpaired surrogate. Legacy
unchecked scalar APIs retain their original indexing contract.

The implementation distinguishes failed Start/StartS search traversal from
Matcher.find's one-unit advancement following an empty match, and Behind versus
BehindS lookbehind traversal. Escaped surrogates remain distinct from NUL.
OpenJDK source is a behavioral reference, not a runtime dependency:
Temurin OpenJDK 21.0.11+10, java.base/java/util/regex/Pattern.java and Matcher.java
in the distribution's lib/src.zip. Existing MIT/Apache-2.0 vendor licensing is
unchanged; no OpenJDK implementation code is copied into the Rust runtime.

Reproduce the actual public-API oracle with Java/javac on PATH:
`cargo test --locked --features bundled --lib java_pattern:: -- --include-ignored --nocapture`.
The Kafka header oracle additionally requires `KAFKA_HOME` pointing to an
unmodified official Kafka distribution (executed with Kafka 4.4.0).
