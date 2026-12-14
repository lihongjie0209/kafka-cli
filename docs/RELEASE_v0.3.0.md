# v0.3.0 — native Kafka CLI

Stable successor to v0.2.1. Product implementation is unchanged from the verified
v0.3.0-rc.3 candidate; this tag updates the embedded package version and release
notes only. The original candidate tags and prerelease remain unchanged.

Highlights:

- Native OAuth assertions/JWT-bearer, HTTPS/mTLS token retrieval and actual
  broker reauthentication, expiry refusal and recovery.
- Same-instance static MIT/Cyrus GSSAPI with keytab/FILE credentials, isolated
  client generations, opt-in cache renewal and bounded acquisition workers.
- Multi-key JKS aliases, PKCS12/JCEKS, encrypted/inline PEM and additional native
  TLS key algorithms.
- Native metadata shell, JMX/RMI discovery/query/TLS/polling/DGC, Connect
  internal-topic and metadata-only plugin-path helpers, and Trogdor REST client.
- Java UTF16 regex/header compatibility, 173 charset decoders, additional
  console formatters and opt-in experimental storage metadata support.

The complete rc.3 Release workflow passed at commit
7f0808599caea17ab64ad208acec092acf5e9e79, including real GNU/musl GSS authentication,
renewal and slow-KDC checks, ARM QEMU runtime checks, both authentication/OAuth
matrices, four Rust1.88 feature combinations and an extracted-source release
build. Stable publication independently requires this tag's complete quality,
source and package gates; candidate results do not replace those gates.

Assets: GNU x86_64, static musl x86_64, static musl aarch64, complete source and
SHA256 sidecars. Packages include compatibility aliases and license inventories.

Scope remains bounded by the independent fixture audits. GNU does not promise
old-glibc compatibility. ARM QEMU is not physical ARM acceptance; CentOS7
containers use the host kernel. GSS cancellation does not forcibly interrupt
blocking C calls. One-second OAuth broker sessions remain a documented
interoperation limit. Arbitrary JVM plugins, JVM sensors and Java workload
processes are not executed by the native client. No universal Kafka
compatibility claim is made.
