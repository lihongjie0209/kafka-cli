# Windows JISAutoDetect public facts

Executed on the host **Windows 11 amd64**, Eclipse Adoptium **JDK
21.0.4+7-LTS**, using `/mnt/d/dev/jdk-21.0.4+7/bin/java.exe` through WSL
interop. This is an actual Windows JDK process, not Linux Java with an altered
`os.name`. No environment variables or system configuration were changed, and
nothing was installed. Source-file launch compiles only the Java test oracle;
no Rust build or Windows Rust binary was executed for this capture.

The existing `ConsoleDeserializerOracle.java` invokes the public official Kafka
4.4.0 `StringDeserializer` with `deserializer.encoding=x-JISAutoDetect`.
`JisAutoDetectChoiceOracle.java` independently uses public `CharsetDecoder`
replacement decoding and `isCharsetDetected()/detectedCharset()`; no JDK
internals or reflection are used. Both process the identical bounded corpus,
creating a fresh decoder for every record. All 382 Kafka outputs equal the
public Charset decoder results.

`manifest.json` freezes runtime identity, Kafka JAR SHA256, both Java source
hashes, the generator hash and facts hash. Kafka JAR:
`kafka-clients-4.4.0.jar`, SHA256
`9e4514622675f9b24c83373d0d5b35dd7a4dba34bad69762fe90a9e54cfb71de`.
Facts SHA256:
`2a08631b299199dfcd1715f018b328c6b1bfdd3f6b1a7338b4b8df15d2de4526`.
The independent Linux catalog/table acceptance used JDK 21.0.11; this small
Windows capture does not claim that the entire JDK versions are equivalent.

Each TSV row contains input bytes in hex, actual detected canonical charset
(`none` means the public decoder had not selected one), Auto output as raw
UTF-16BE code-unit bytes, explicit Shift_JIS output in the same format, explicit
windows-31j output, and official Kafka output as base64 UTF-8. Empty fields
represent empty input/output, not a missing observation.

Selection counts: **316 windows-31j, 14 EUC-JP, 15 ISO-2022-JP, 37 none**.
**158** rows distinguish the explicit Shift_JIS and windows-31j mappings.
Examples:

| Input hex | Detected | Auto UTF-16BE | Shift_JIS UTF-16BE |
| --- | --- | --- | --- |
| `8160` | windows-31j | `ff5e` | `301c` |
| `8740` | windows-31j | `2460` | `fffd0040` |
| `ed40` | windows-31j | `7e8a` | `fffd0040` |
| `fa40` | windows-31j | `2170` | `fffd0040` |
| `a4a2` | windows-31j | `ff64ff62` | `ff64ff62` |
| `a4a2a4a4` | EUC-JP | `30423044` | `ff64ff62ff64ff64` |
| `81` | none | `fffd` | `fffd` |
| `817f` | windows-31j | `fffd007f` | `fffd007f` |

The rest cover extension lead/trail boundaries, ISO-2022, EUC ambiguity,
truncation, illegal bytes, leading ASCII/controls, repeated independent records
and a deterministic 96-record malformed/random tail. This is a finite sample,
not exhaustive Windows charset or platform acceptance.

Reproduce from the worktree without installing Java or changing environment:

```sh
python3 tests/fixtures/freeze_windows_jis_oracle.py \
  --java '/mnt/d/dev/jdk-21.0.4+7/bin/java.exe' \
  --kafka-jar /root/code/kafka-cli/.kafka/kafka_2.13-4.4.0/libs/kafka-clients-4.4.0.jar \
  --output /tmp/kafka-windows-jis-frozen
```

The non-ignored Rust test
`console_deserializer::charset::tests::windows_jis_autodetect_matches_frozen_public_jdk_and_kafka_facts`
uses only a `cfg(test)` constructor to supply the existing windows-31j candidate
to the unchanged Auto algorithm on Linux. It also checks the two explicit
native tables against every frozen row. Production platform selection and the
algorithm are untouched. **Rust compilation/execution is delegated to the
parent's existing target and is pending in this capture**; Windows Rust
execution remains unverified. Java log: `/tmp/kafka-windows-jis-oracle.log`.
