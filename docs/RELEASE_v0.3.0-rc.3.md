# v0.3.0-rc.3 — native capability verification candidate

This prerelease does not replace v0.2.1 stable. The rc.1 and rc.2 tags remain
unchanged as failed verification candidates; their gates prevented publication.
Native capability additions and interoperability limits are described in
`docs/RELEASE_v0.3.0-rc.1.md` and the independent fixture audits.

This candidate retains the rc.2 strict symbol-table, storage-oracle and Connect
credential-fixture corrections, and adds:

- A nonempty runner array compatible with CentOS7 Bash4.2 under `set -u`.
  The corrected script passed all 14 offline store initialization and 11 refusal
  cases in a network-isolated CentOS7 container using the actual rc.2 musl ELF.
- SDK fixture and acceptance-example lint corrections without authentication
  logic changes. Local Rust1.96 native-gssapi all-targets strict Clippy passed.
- Self-contained encrypted Ed448/DSA Java key-oracle generation for JMX tests,
  retaining all real TLS/query/negative/session-cleanup assertions instead of
  requiring an unconfigured temporary directory.

Publication still requires complete quality checks, all three platform archives,
real KDC authentication/renewal checks, alias/license/hash verification, and a
Rust1.88 release build from the extracted source archive. Prior candidates'
passing jobs are not substituted for this candidate's required jobs.

Expected assets: GNU x86_64, static musl x86_64, static musl aarch64, complete
source and SHA256 sidecars. GNU does not promise old-glibc compatibility. ARM
QEMU checks are not physical ARM acceptance; CentOS7 containers use the host
kernel. GSS cancellation does not forcibly interrupt blocking C calls. The
OAuth one-second-session limitation is unchanged. Arbitrary JVM plugins and
workloads are not executed by the native client.
