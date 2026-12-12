# API contracts and tested compatibility

The original unchecked APIs retain scalar offsets for existing callers. They
cannot represent Java split boundaries inside a supplementary character.

Kafka CLI uses the checked `try_*` APIs, which operate on Java UTF-16 units,
report resource-limit errors, and return UTF-16 offsets. Explicit `*_utf16`
entry points accept unpaired surrogates. `try_split_utf16` returns raw units so
subsequent literal separator/null-marker operations preserve those units.
String-returning checked APIs encode only at the final boundary, replacing
unpaired surrogates with ASCII `?`, as Java's default UTF-8 encoder does.

An empty pattern on `🙂a` splits between the surrogate halves. This affects
matched text and split counts, not merely offset integers; converting scalar
offsets afterward cannot fix it.

Executed differential tests use public OpenJDK 21 Pattern/Matcher APIs and the
official Kafka 4.4 LineMessageReader. They are finite evidence, not a claim of
complete equivalence for all Java patterns or JDK releases. See
[KAFKA_CLI_PATCH.md](KAFKA_CLI_PATCH.md) for commands and provenance.
