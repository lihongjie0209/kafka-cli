# Native plugin-path metadata scope

Official source baseline: `/root/code/kafka` 89ccd6a, Kafka 4.4.0.
`tools/src/main/java/org/apache/kafka/tools/ConnectPluginPath.java` calls both
ReflectionScanner and ServiceLoaderScanner in `runCommand`; `handlePlugin` adds
or removes manifests according to **runtime** loadability. In
`connect/runtime/src/main/java/org/apache/kafka/connect/runtime/isolation/ReflectionScanner.java:75`
`getDeclaredConstructor().newInstance()` executes arbitrary plugin code;
`PluginScanner.java:198` invokes `Versioned.version()`. Those outcomes cannot be
inferred from class-file presence or a constructor signature.

Native `list` and `sync-manifests` consequently require `--metadata-only`.
`runtime_loadable` and `plugin_version` are null; static eligibility is a separate
fact. A public, concrete subtype with public zero-argument constructor is a static
candidate, including a plugin whose constructor would throw. Static sync adds
candidates and removes declarations whose class file is absent (unless
`--keep-not-found`), not plugins proven unloadable in a JVM. This is an explicit
native metadata mode, not full equivalence to the original executable scanner.
Missing superclass bytecode means the subtype cannot be proven; it is not
invented. Duplicate class definitions fail instead of guessing classloader order.
Version-specific classes under META-INF are not interpreted as baseline classes.

Provider options mirror the tool: repeatable `--plugin-location`, `--plugin-path`
and `--worker-config`. Worker config supplies only `plugin.path`; no worker or
third-party constructor starts. Multi-JAR additions use the same
`connect-plugin-path-shim-1.0.0.jar` name as ManifestWorkspace; existing archives
are rewritten only for removed declarations. Single-JAR and loose-class service
files are supported. All input/CRC/class/signature validation and serialization
plans complete before writes. Signed archives requiring modification are refused.
Per-file replacement is atomic; an I/O failure across several outputs can still
leave earlier replacements applied, as with the original tool's multi-file sync.
JAR payloads other than service files are retained, but ZIP compression, timestamps
and directory attributes are not preserved byte-for-byte. JVM signature validity
is never asserted after a rewrite.

Codec boundaries: ordinary unencrypted ZIP store/deflate, no ZIP64/multidisk;
256 MiB archive/expanded limit, 32 MiB per entry, checked lengths/CRC, no extraction
of entry names to filesystem. Class hierarchy and directory traversal are bounded.
No Java helper or Python runtime participates in the product command.

Real fixture: `verify_connect_plugin_path.py`; ignored wrapper:
`tests/kafka_connect_plugin_path_integration.rs`. It compiles real Converter
implementations and uses the official tool as a JVM loadability/manifest readback
oracle. Actual CLI acceptance passed on 2026-12-12 after parent CLI integration
315b720 (worker merge aa22b6d). Evidence: `/tmp/controller-plugin-path-live.log`
and `/tmp/kafka-native-plugin-path-1_2uyig4`.
Frozen `/tmp/kafka-connect-plugin-acceptance-bin` SHA256:
`e13328c50ff636be322840c6ae5dc5fc6b5d8a019c30c575aa255da8c41ee213`.

All three assertion groups passed: real compiled Converter metadata and official
runtime/version oracle; deflated JAR parsing, dry-run byte equality, idempotent
service writing and unchanged class/resource payloads; missing declaration
keep/removal, multi-JAR shim and directory service files with official Java
readback; worker-config/plugin-path providers; throwing-constructor unknown
distinction; missing metadata-mode rejection; signed archive all-location
preflight with both selected JAR hashes unchanged. The constructor failure is
intentionally not treated as a static eligibility failure or native runtime
success. No broker was started. Every javac/Java subprocess completed synchronously;
cleanup.json records success. The fixture process exited zero, with no remaining
fixture/official-tool process.

Three actually exported unit tests passed, including all-prefix ZIP truncation
and CRC rejection. Rust 1.88 library check passed before parent regex integration;
strict library Clippy passed for the plugin module. After parent integration,
strict lib/wrapper Clippy found only separately owned commands.rs redundant clone
and consume length lints at parent 315b720; no plugin-path diagnostic. Logs:
`/tmp/controller-plugin-path-unit.log`, `/tmp/controller-plugin-path-check188.log`,
`/tmp/controller-plugin-path-clippy.log`, `/tmp/controller-plugin-path-final-clippy.log`.
The tested binary is debug/bundled, not a release or musl build.
