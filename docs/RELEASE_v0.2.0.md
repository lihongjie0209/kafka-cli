# v0.2.0

Native Rust Kafka CLI with 33 compatible tool entry points. This release adds
controller-only administration and broker-input isolation, native TLS/mTLS,
SCRAM/delegation-token login and bounded JKS support; genuine offline storage
checkpoints and log decoders; asynchronous Share acknowledgements and partial
results; topic pagination, group/Streams/transaction recovery coverage, and
native performance dates/statistics.

Release hardening includes deadline-bounded recovery from transient consumer
transport notifications and a persistent Share SIGINT listener during pending
acknowledgements. Quality jobs use the locally validated Rust1.96 toolchain on
Ubuntu24.04; release and extracted-source builds retain Rust1.88. Heavy replica
oracle tests run sequentially without removing fault assertions.

Pre-publication ordinary tests: 490 passed, 0 failed, 47 ignored (407 library
tests); strict Clippy and formatting passed. Ignored environment-dependent
tests are not counted as passed by this ordinary test command.

Runtime requires no Java or Python. Java/Python and broker plugins are used only
by development fixtures. Arbitrary JVM plugins/sensors and version/endpoint
limitations remain documented in `KAFKA_COMPATIBILITY_REPORT.zh-CN.md`.

Distribution targets: x86_64 GNU/Linux, static x86_64 musl and aarch64 musl,
plus complete source with patched dependencies, licenses and SHA256 sidecars.
Use x86_64 musl for CentOS 7; GNU binaries are not an old-glibc compatibility
claim. ARM emulator smoke checks are not full ARM hardware acceptance.

Publication is gated on CI quality, all platform archives, extracted aliases,
license/hash checks and a Rust1.88 build of the extracted source archive.
