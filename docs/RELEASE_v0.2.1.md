# v0.2.1

Native Rust Kafka CLI with 33 compatible tool entry points, including
controller-only administration, isolated broker credentials, TLS/mTLS,
SCRAM/delegation-token authentication, bounded JKS support, offline storage
and log decoders, asynchronous Share acknowledgements, topic pagination,
Streams/transaction recovery, and native performance dates/statistics.

The v0.2.0 candidate was not published: quality gates caught token-cache
visibility and Share partial-result fixture timing failures. Its Git tag is
preserved; this candidate will be built and verified independently.

Token lifecycle fixtures now wait for bounded, successful describe predicates
before checking renew/expiry. Share partial-result fixtures stage genuine
partition acquisition blocks with connection/session guards before injecting
the real broker ACK failure; success/retry assertions remain unchanged.

Consumer transport recovery stays within one timeout budget. Share shutdown
keeps a persistent SIGINT listener while acknowledgements are pending.
Quality jobs use Rust 1.96 on Ubuntu 24.04; release and extracted-source
builds use Rust 1.88. Fault assertions remain enabled.

Runtime requires no Java or Python. JVM plugins/sensors, calendar differences,
and version/endpoint limitations remain documented in the compatibility report.

Assets include complete source, licenses, SHA256 sidecars, and these targets:

- x86_64 GNU/Linux
- Static x86_64 musl (use this for CentOS 7)
- Static aarch64 musl

GNU binaries do not claim old-glibc compatibility. ARM emulator smoke checks
are not full ARM hardware acceptance. Publication requires all quality gates,
platform archives, alias/license/hash checks, and an actual Rust 1.88 build
of the extracted source archive to succeed.
