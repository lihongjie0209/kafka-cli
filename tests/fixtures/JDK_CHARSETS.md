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

## Multibyte increment

The following 41 canonical decoders execute natively from frozen token tables:
Big5, Big5-HKSCS, EUC-JP, EUC-KR, GB18030, GB2312, GBK, JIS_X0212-1990,
Shift_JIS, windows-31j, x-Big5-HKSCS-2001, x-Big5-Solaris, x-euc-jp-linux,
x-EUC-TW, x-eucJP-Open, x-IBM1381, x-IBM1383, x-IBM29626C, x-IBM300,
x-IBM33722, x-IBM834, x-IBM942, x-IBM942C, x-IBM943, x-IBM943C, x-IBM948,
x-IBM949, x-IBM949C, x-IBM950, x-IBM964, x-IBM970, x-JIS0208, x-Johab,
x-MS932_0213, x-MS950-HKSCS, x-MS950-HKSCS-XP, x-mswin-936, x-PCK,
x-SJIS_0213, x-windows-949 and x-windows-950.

`GenerateJdkMultibyte.java` queries public CharsetDecoder REPORT outcomes:
valid token UTF-16 output, incomplete prefixes and exact malformed/unmappable
consumption lengths. Equal continuation nodes are deduplicated. GB18030's
1,587,600 four-byte pointers are exhaustively queried and represented by 224
contiguous ranges. JIS0213 combining outputs remain multi-unit strings.
The Rust interpreter consumes the frozen byte transitions, retaining raw UTF-16
units until final Java-compatible UTF-8 output; no Java/Python runtime is used.
Approximately 2.1 MiB of checked-in gzip/base64 assets are loaded lazily per
encoding, with an 8 MiB decompression bound and fixed catalog-derived bounds.

Regenerate all 41 assets with the pinned JDK:

```sh
java -Xmx256m -XX:ActiveProcessorCount=2 \
  tests/fixtures/GenerateJdkMultibyte.java src/charset_data
```

`jdk_multibyte_manifest.json` records the generator SHA-256 and each asset's
SHA-256, node/string/range counts and decompressed size. The generator and
interpreter carry the project's Apache-2.0 license; assets are generated public
API mapping facts, without copied JDK implementation code.

Actual Kafka StringDeserializer differential acceptance: **4,782,045 cases,
zero differences**, covering all 156 canonical decoders now implemented in
the catalog. This includes all two-byte combinations for each multibyte
charset, every GB18030 four-byte pointer, complete tested EUC extension planes,
aliases, truncated tokens and deterministic malformed/random inputs. Expected
values come from the actual Kafka class, independently of the generated tables.
The finite run does not claim arbitrary JDK version/provider equivalence.

Names must match the frozen JDK canonical/alias table, ignoring ASCII case but
without trimming. WHATWG-only labels and unknown names are rejected before
encoding_rs fallback; encoding_rs is never the authority for Java aliases.
The remaining 15 stateful decoders, ISCII91 and JISAutoDetect are still pending
native completion at this increment, rather than permanent SDK restrictions.

The independent `CharsetNameOracle.java` base64-frames names, so invalid tab and
newline names are tested unchanged against the actual Kafka class. All **906**
known/unknown name cases passed, including leading/trailing whitespace,
`replacement`, `x-user-defined` and `iso-8859-8-i` rejection. A non-ignored gate
test also checks accepted aliases and rejected WHATWG-only labels.
Multibyte-increment strict all-targets bundled clippy and fmt both exited 0.

## ISCII91 increment

`x-ISCII91` now uses a native 217-state context transducer. Public JDK API
observations retain incremental output and EOF flush, including delayed
characters, nukta composition, halant ZWJ/ZWNJ behavior, ATR/EXT replacement,
and the JDK's noncharacter output where applicable. The generator uses a fresh
decoder for each independent observation, rather than assuming reset clears
all ISCII implementation context. No JDK implementation code is copied.

```sh
java -Xmx256m -XX:ActiveProcessorCount=2 \
  tests/fixtures/GenerateJdkIscii.java src/charset_data/x-ISCII91.b64
```

Generator SHA-256:
`354bc64e21be091ab08b23c1b615ed9cf4433688b38e1283af6517e2fd95e262`.
Generated asset SHA-256:
`aef2e0233f53623f6fb1ea508d950944cd5e37fdae2f350659071115d52dfcc5`.
Both generator and implementation are Apache-2.0; the compressed table contains
public API observation facts. Bounded state/string counts and decompression
size protect the native table loader. This brings the native catalog to 157
canonical decoders, with the stateful and autodetect queues still pending.

Actual Kafka `StringDeserializer` ISCII acceptance: **329,350 cases, zero
differences**. This covers all two-byte inputs, every two-byte prefix followed
by halant/nukta/ATR/EXT, aliases, truncation and deterministic random arrays.
Non-ignored regressions retain representative context and EOF behavior.
Reproduce with the earlier test command and filter
`actual_kafka_iscii_context_oracle -- --ignored --nocapture`.
ISCII-increment all-targets bundled strict clippy and fmt both exited 0.

## Stateful increment

All 15 JDK stateful canonical names now execute native token/state tables:
ISO-2022-JP, ISO-2022-JP-2, ISO-2022-CN, ISO-2022-KR,
x-ISO-2022-CN-CNS, x-ISO-2022-CN-GB, x-windows-50220,
x-windows-50221, x-windows-iso2022jp, x-IBM930, x-IBM933,
x-IBM935, x-IBM937, x-IBM939 and x-IBM1364.

`GenerateJdkStateful.java` observes control states through public REPORT decoder
outcomes and complete two-byte witnesses, with SI/SO/SS2/SS3 prologues where
applicable. It also derives distinguishing witnesses and observes post-token
state after both emitted output and errors. This captures CN's designation
reset after escape processing; retaining state only for zero-output control
tokens would give incorrect continuation after valid or unmappable SS2/SS3.
The Rust interpreter applies those explicit post-token effects before continuing.
No JDK implementation source is copied or loaded by runtime.

```sh
mkdir -p target/charset-generator
javac -J-Xmx128m -d target/charset-generator \
  tests/fixtures/GenerateJdkMultibyte.java tests/fixtures/GenerateJdkStateful.java
java -Xmx256m -XX:ActiveProcessorCount=2 -cp target/charset-generator \
  GenerateJdkStateful src/charset_data
```

`jdk_stateful_manifest.json` freezes generator/asset SHA-256 values, state and
node counts, post-token-effect counts and decompressed sizes. The JCS4 assets
are Apache-2.0 public API facts. Observed state counts are two for EBCDIC/KR,
four for CN, and 16 or 25 for JP variants. Equal token subtrees are deduplicated.

Actual Kafka StringDeserializer acceptance: **6,515,870 cases, zero differences**
across all 15 names. This retains all six initially failing CN continuations
and adds valid single-shift continuation cases. It covers every two-byte input,
all two-byte payloads after tested shift/designator/escape prefixes, malformed
escape namespaces, control chains and deterministic random input. It does not
claim the full cross product of every state and arbitrary-length byte string.
Reproduce with `actual_kafka_stateful_charset_oracle -- --ignored --nocapture`.
The oracle remains under `console_deserializer::charset::tests::` for the parent
CI job; wiring a job is not evidence of a remote run.

The catalog now has 172 native canonical decoders; JISAutoDetect remains queued,
followed by bounded catalog/table Result propagation before final completion.
After merging the parent's N16 formatter wiring `3526edd`, stateful-increment
strict all-targets bundled clippy and fmt both exited 0. No protected formatter,
auth, commands or CI implementation is changed by this charset increment.
All nine non-ignored console-deserializer tests passed, including regressions
for the six CN failures, valid SS2 continuation, JP SI restoration and KR/EBCDIC
shift behavior; five oracle tests remained ignored in that native-only run.

## JISAutoDetect increment

`x-JISAutoDetect` now selects among native ISO-2022-JP, EUC-JP and Shift_JIS
using REPORT probes, complete-byte progress and the JDK's ambiguity heuristic.
Leading plain ASCII is preserved before detection; an undetermined truncated
prefix is replaced without inventing an encoding choice. Selection is fresh
for each record. Windows selects the built-in windows-31j table for the SJIS
candidate, matching the platform-dependent JDK choice. The original acceptance
uses Linux JDK 21.0.11. A later finite actual Windows JDK 21.0.4+7 capture is
recorded in [windows-jis/README.md](windows-jis/README.md), including public
`detectedCharset()` and official Kafka StringDeserializer facts. Windows Rust
binary execution remains unverified; the Linux-side Windows-candidate test is
separate from the earlier full Linux oracle run.
OpenJDK's JISAutoDetect.java is a behavioral reference; no implementation source
is copied into the Rust runtime and no JVM is invoked by detection.

Actual Kafka StringDeserializer acceptance: **526,116 cases, zero differences**,
including all two-byte inputs, seven complete byte-pair/middle-byte matrices,
EUC/SJIS ambiguous Japanese text, ISO-2022 prefixes, leading ASCII controls,
truncation and deterministic malformed/random input. The ignored oracle stays
under `console_deserializer::charset::tests::actual_kafka_jis_autodetect_oracle`.
The native catalog now routes all **173** canonical JDK names, with their frozen
aliases. Arbitrary external JVM CharsetProvider implementations are not loaded.

Auto-increment all-targets bundled strict clippy and fmt both exited 0.
Catalog/table bounded Result validation remains the final N06 hardening step;
this section does not prematurely mark that work complete or claim remote CI.
The native-only console-deserializer run passed all ten selected tests, with
six Java-dependent oracles ignored; ambiguity, leading controls, incomplete
input and independent record selection have non-ignored regressions.

## Bounded validation and final finite catalog acceptance

Catalog JSON, kind/name specifications and mapping dimensions now return
checked errors before an executable decoder handle exists. Native rendering
uses typed decoder variants rather than unchecked Unicode name dispatch.
There is no encoding_rs label fallback: only the pinned JDK canonical/alias
catalog determines accepted names. Unknown labels remain configuration errors.

Token/ISCII loaders validate base64/gzip/CRC, an 8 MiB decompression limit,
versions, bounded counts, exact termination, scalar/pool/node/state/effect
references, nonzero error progress and acyclic four-byte token paths. GB18030
markers must occur on valid lead/digit paths and use complete contiguous safe
ranges. Invalid embedded artifacts return configuration errors; they cannot
silently select another decoder. The catalog JSON is limited to 1 MiB.

Six non-ignored corruption tests cover malformed JSON/kinds/names/mappings,
duplicate aliases, CRC/trailing bytes/size limits, truncated tables, invalid
references, cycles, zero progress, GB marker/range errors and ISCII transitions.
Together with existing native regressions, all **16 native-only selected tests
passed**, with six Java-dependent tests ignored in that run.

After this refactor the parent's exact charset-module ignored-test filter was
executed locally, serially: **five tests passed**. The complete catalog oracle
compared **12,153,381 cases across all 173 canonical names**, with zero
differences. The independent name oracle passed **973 name cases**, including
official `+euro` aliases and invalid whitespace/WHATWG labels. Dedicated ISCII,
autodetect and stateful oracles again passed 329,350 / 526,116 / 6,515,870 cases.
The fixture streams requests/responses and borrows frozen names, retaining all
assertions and exact response counts without buffering the full oracle output.
All-targets bundled strict clippy and fmt passed. These are local results;
the CI job is configured, and no remote CI success is asserted here.

This completes the finite JDK 21 builtin decoder implementation and artifact
validation. The evidence remains bounded to the recorded JDK/platform/corpus;
Windows autodetect selection and arbitrary other JDK releases are unverified,
and third-party JVM CharsetProvider execution remains outside the native model.

## Actual broker and production binary samples

`verify_jdk_charsets_live.py` starts official Kafka 4.4.0 using a Rust-formatted
4.4-IV2 directory, sends exact arbitrary bytes with the official ByteArray
producer, and compares the Rust executable against official ConsoleConsumer
stdout. All **14 representative records** matched byte-for-byte: IBM/EBCDIC
and `+euro` alias, UTF32/BOM/surrogate, UTF16 BOM, CESU8, GB18030, EUC-TW,
EBCDIC shifts, CN error/output continuation, ISCII and both Japanese autodetect
choices. This is representative broker coverage, not all 173 charsets live.

The native consumer runs with empty PATH and without JAVA_HOME, CLASSPATH or
Kafka-home environment variables. Its only executable is the newly built
Rust CLI; Java is used solely for the broker, producer and independent oracle.
Tested native binary SHA-256:
`16d73e50a7091284a581a9d1cada16f772831ef936ba7870f93ed9abeb8cec4d`.

Three actual negative cases (`replacement`, `x-user-defined`, trailing-space
UTF8 label) preserve an explicit difference: the official DefaultMessageFormatter
catches deserializer initialization failure, logs an error, writes raw record
bytes and exits 0. Native configuration rejects it before output, exits nonzero
and does not panic. The fixture strongly asserts both behaviors; it does not
count Java's raw fallback as successful decoding. The underlying official
StringDeserializer name oracle independently rejects those labels too.

```sh
python3 -B tests/fixtures/verify_jdk_charsets_live.py \
  --binary TARGET/debug/kafka --kafka-home KAFKA_4_4_HOME --keep
```

The local fixture exited 0, with cleanup reporting broker exited and no forced
kill. It preserves a path-free JSON result plus command outputs when requested.
This live fixture has not been wired into or claimed as a completed remote CI run.
