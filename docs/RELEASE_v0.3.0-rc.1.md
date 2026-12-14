# v0.3.0-rc.1 — native capability verification candidate

This is a **prerelease verification candidate**, not a replacement for v0.2.1
stable. Publishing is gated on the complete quality workflow, three platform
archives, checksum/alias/license checks and a Rust1.88 release build from the
extracted source archive. The tag alone does not mean these gates passed.

Highlights since v0.2.1:

- Native OAuth assertions/JWT-bearer, HTTPS/mTLS token retrieval and actual
  broker reauthentication/expiry/recovery; no external login helper.
- Same-instance static MIT/Cyrus GSSAPI, keytab/FILE credentials, isolated
  client generations, opt-in cache renewal and bounded acquisition workers.
- Multi-key JKS aliases, PKCS12/JCEKS, encrypted/inline PEM and additional native
  TLS key algorithms.
- Native metadata shell, JMX/RMI discovery/query/TLS/polling/DGC, Connect
  internal-topic and metadata-only plugin-path helpers, and Trogdor REST client.
- Native Java UTF16 regex/header behavior, locale/calendar formatting,
  173 charset decoders, additional console formatters and storage4.4 opt-in.

The local bounded closeout passed 651 non-ignored default tests and the documented
real Kafka/KDC matrices. See `docs/NATIVE_CLOSEOUT_2026-12-14.md` and individual
fixture audits for exact feature, version and artifact boundaries. Local results
do not substitute for this candidate's remote build and runtime checks.

Expected assets: GNU x86_64, static musl x86_64, static musl aarch64, complete
source archive and SHA256 sidecars. GNU binaries do not promise old-glibc
compatibility. ARM QEMU acceptance is not ARM hardware acceptance.

GSS blocking C calls are not forcibly interruptible; cancellation bounds caller
waiting and discards late results. OAuth one-second broker sessions remain a
documented interoperation limit; the refresh fixture uses five-second sessions.
Arbitrary JVM plugins/classes, JVM internal sensors and Java workload processes
are not executed by the native client. No claim of universal Kafka compatibility.
