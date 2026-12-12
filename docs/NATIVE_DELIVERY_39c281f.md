# Final local delivery audit: 39c281f (unreleased)

The frozen source revision is
`39c281f6f8c0922bad2538176c2ee71ff2c0fa16`, including the native TLS CI prerequisites
and strict documentation-lint correction. Version remains **0.1.2**. These are
local **default/native debug** audit artifacts, not a new release. No publishing,
remote change or local musl build was performed.

This document was written **after** the archives were created. It and its own
subsequent report commit are not contained in the frozen source archive. The
child merge commit was not used as the archive revision. Earlier `c152862`
archives remain preparation evidence only.

## Artifacts

All final artifacts are under `/tmp/kafka-cli-39c281f-debug-delivery/`.

| File | SHA256 |
| --- | --- |
| `kafka-cli-v0.1.2-39c281f-debug-source.tar.gz` | `1774edd34b88b448a63537749657b3b435788864e7130ddce43dcc092f721edc` |
| `kafka-cli-v0.1.2-39c281f-debug-x86_64-unknown-linux-gnu.tar.gz` | `da2ca9490c02d5b4166ea51e12a40821078adbb3154ef5568702c2b8a0666bbe` |
| Packaged executable `kafka` | `09e1dd8cd60d4caf6d5bcae67e4e779169302c98a01fce9f5a55025e4026b235` |

Both archive `.sha256` sidecars passed `sha256sum --check`. The executable in the
binary tar was hashed independently and matches the actual newly built debug
executable (243949328 bytes).

## Source verification

Creation explicitly used the parent revision:

```sh
python3 scripts/package-native.py source --version 0.1.2 \
  --revision 39c281f6f8c0922bad2538176c2ee71ff2c0fa16 \
  --output /tmp/kafka-cli-39c281f-debug-delivery/kafka-cli-v0.1.2-39c281f-debug-source.tar.gz
```

Before packaging, both the critical-path diff (`Cargo.toml`, `Cargo.lock`, `src`,
`vendor`) and full tracked-tree diff against the parent revision were empty.
Safe extraction and `required()` validation succeeded. All **690 tracked files**,
including **497 vendor files**, match the parent's `git ls-tree`: exact paths,
file content Git blobs and executable mode bits. This includes vendor patch
manifests/build targets, schemas, project/component licenses and Cargo.lock.

Extracted `cargo +1.88.0 metadata --locked --format-version 1` passed in both
default/native (326 resolved packages) and bundled (329) configurations. All five
local manifests (project and four patches) resolve inside the extracted source;
no workspace-external path dependency or submodule is required. Declared MSRVs
in those metadata sets contain no value above 1.88; absent declarations and
foreign-target builds are not assumed validated by that observation.

Evidence retained in the artifact directory:

* `source-tracked-manifest.json`: every tracked path, Git blob, size and SHA256.
* `source-metadata-native.json` and `source-metadata-bundled.json`.
* `source-verification.json` and `extracted-source/`.

**No standalone extracted-source compile was run in this final round.** This
source evidence is metadata/path/full-content verification, not a new release
build or a registry-independent offline Cargo mirror.

## Actual Rust 1.88 compilation and binary verification

Compiler: `rustc 1.88.0 (6b00bc388 2025-06-23)`, host
`x86_64-unknown-linux-gnu`. Using the existing isolated MSRV target, the final
`cargo +1.88.0 check --locked --lib --bin kafka` passed in **0.14 seconds**. The
actual default/native debug build completed in **2m08s**; a subsequent
code-equivalent invocation completed in 0.34s. Its compiled inputs match the
final revision: product code remained the `a57cc57` tree, and subsequent source
changes were fixtures/docs/CI only. No old release executable was substituted.

Binary creation passed `--features ''` explicitly. The resulting native debug
archive passed `scripts/verify-release-package.sh`: actual version `kafka 0.1.2`,
help, **33 installed compatibility aliases**, all supplied license-file nonempty
and SHA256 checks, and schema attribution. Inventory covers **191 normal/build
packages and 412 listed license/notice entries**, including target edges and
excluding dev-only packages; schema/project texts are retained additionally.

ELF inspection confirms x86-64 GNU/Linux, debug information present and not
stripped. Dynamic dependencies all resolve on this host:

```text
libz.so.1
libssl.so.3
libcrypto.so.3
libgcc_s.so.1
libm.so.6
libc.so.6
ld-linux-x86-64.so.2
```

This is **not bundled, release, static, old-glibc, musl or cross-target evidence**.
In particular OpenSSL 3 shared libraries are runtime requirements of this local
native debug artifact. The historical bundled release in the old package cache
was not reused as final-tree evidence. No broker matrix was rerun for packaging.

Detailed final proof: `delivery-proof.json` in the artifact directory. Logs:
`/tmp/controller-final-39c281f-msrv188-check.log`,
`/tmp/controller-final-39c281f-source-package.json`,
`/tmp/controller-final-39c281f-source-verification.log`,
`/tmp/controller-final-39c281f-binary-package.json`,
`/tmp/controller-final-39c281f-binary-verification.log`,
`/tmp/controller-final-39c281f-elf.log`. The preparation debug-build log is
`/tmp/controller-prepare-debug188.log`; the source/binary archive creation and
final checks above are bound explicitly to the frozen parent source revision.
