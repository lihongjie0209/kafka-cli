# Native delivery artifacts

The supported delivery is a native binary archive plus a complete source
archive. `publish = false` intentionally blocks crates.io publication while local
dependency patches are necessary. Cargo's normalized `.crate` removes local
`[patch]` entries and excludes nested vendor packages even when include patterns
name them. `cargo package --list --locked` is useful for inspection; its output is
not the supported patched source delivery and must not be advertised as such.

## Create archives

Archive tooling requires Python 3.12+, Git and Cargo. Commit the source changes
first. Source archives use `git archive HEAD`, retaining
the original Cargo.toml and Cargo.lock, complete tracked vendor trees and patches,
schema data, schema attribution, project LICENSE/NOTICE and build scripts.
They do not include local untracked files, caches or absolute workspace paths.

```sh
python3 scripts/package-native.py source --version 0.1.2 \
  --output /tmp/kafka-cli-v0.1.2-source.tar.gz

CARGO_TARGET_DIR=/tmp/kafka-standalone-build CARGO_BUILD_JOBS=4 \
  python3 scripts/package-native.py verify-source \
  /tmp/kafka-cli-v0.1.2-source.tar.gz --toolchain 1.88.0

python3 scripts/package-native.py binary --version 0.1.2 \
  --target x86_64-unknown-linux-gnu \
  --binary /tmp/kafka-standalone-build/x86_64-unknown-linux-gnu/release/kafka \
  --output /tmp/kafka-cli-v0.1.2-x86_64-unknown-linux-gnu.tar.gz
bash scripts/verify-release-package.sh \
  /tmp/kafka-cli-v0.1.2-x86_64-unknown-linux-gnu.tar.gz 0.1.2
```

Both creation modes return JSON with absolute archive/checksum paths and SHA256,
and write a `.sha256` sidecar. Binary mode accepts an optional executable
`--runner` for foreign-architecture version checks. The source verifier safely
extracts one package directory, validates patch/lib/build target files, runs
`cargo metadata --locked`, rejects workspace-external path dependencies, then
performs a release build and binary smoke test. Local verification is explicitly
Linux glibc-only. Ordinary Cargo registry dependencies still require an available
registry/cache; this is a complete project source archive, not an offline Cargo
registry mirror. Set `--features ''` to verify the default/native configuration.

Binary creation validates `--version`, copies LICENSE and NOTICE, and gathers
the supplied license/notice texts of the Cargo normal/build dependency closure into
THIRD_PARTY_LICENSES with names, versions, SPDX metadata, file paths and SHA256.
The conservative inventory includes build dependencies and target-specific
edges; dev-only dependencies are excluded. It also retains nested vendored component licenses and Kafka schema
attribution. A package without supplied license text blocks archive creation
unless an exact reviewed override exists in `licenses/package-overrides.json`.
Overrides retain a fixed upstream commit's license grant plus canonical license
text and enforce the source/digest pins; missing or empty files still fail.
Pass `--features ''` when packaging a default/native build.
The extracted binary verifier checks these texts and hashes as well as all 33
script compatibility aliases. Python is an archive/build tool only, not a runtime
dependency of the delivered executable.

The release workflow integration is owned by the parent agent; these scripts do
not publish anything or modify CI/release configuration.

## Local delivery audit (2026-12-12)

Linux glibc validation used independent target directories; no local musl build,
registry publication, patch-crate publication or release/CI change was performed.

* Declared Rust 1.88: `cargo +1.88.0 check --locked --lib --bin kafka` passed in
  default/native mode. Metadata for 326 resolved packages declared no MSRV above
  1.88. Missing dependency MSRV declarations are not assumed proof for every
  foreign target; the actual build evidence below is Linux x86_64 glibc.
* The complete source archive of exact revision
  `bfd329bf3943bdbc7610ba30f43652c4297eebce` retained all 577 tracked files,
  including 461 vendor files. Extracted metadata confirmed local patch paths
  remain inside the archive. Rust 1.88.0 then completed the locked bundled glibc
  release build and `--version`/`--help` smoke in 6m37s. The verified compiler
  therefore remains 1.88; no dependency downgrade or mass lockfile update was
  needed.
* The resulting release binary archive passed extraction, version/help, all 33
  aliases and license inventory verification. Inventory: 194 normal/build
  packages across target edges, 421 license/notice files; dev-only packages are
  excluded. The three reviewed omissions are crc32c 0.6.8 and r-efi 5.3.0/6.0.0.
* Both archive creation and extracted verification rejected missing and empty
  license text in four negative checks. Optimized Python execution is rejected
  explicitly so assertions cannot silently disable validation.
* Actual bundled ELF NEEDED entries: libz.so.1, libgcc_s.so.1, libm.so.6,
  libc.so.6 and ld-linux-x86-64.so.2. There is no shared librdkafka, curl,
  OpenSSL or JVM dependency. This is not a fully static binary or a validation
  of a particular older glibc distribution.
* `cargo package --list --locked` and `cargo package --locked --no-verify`
  succeeded for inspection. The latter packaged 118 files but excluded vendor
  subpackages and normalized away patch entries. It is not the verified source
  archive and was not published. Cargo reported existing yanked-version warnings
  for serde/serde_core/serde_derive 1.0.229, chacha20 0.10.1 and pin-project-lite
  0.2.17; those locked dependencies were preserved.

Local review artifacts (not published release assets):

| Artifact | SHA256 |
| --- | --- |
| `/tmp/kafka-cli-v0.1.2-source.tar.gz` | `19654ba8fb79af833f6295e45b1ce73ae777ed2855cf80a88f6f799e1eaf997e` |
| `/tmp/kafka-cli-v0.1.2-x86_64-unknown-linux-gnu.tar.gz` | `a7271d8aa2820e338d68e7b30d6b1e0ebeafe8b9e7fda72f6bbbf0d5411ebca1` |
| Built `kafka` executable | `90876ff104f2ab1d5ef6b438f6b0115880401eaeb57c2d4802986ca2ad9a1a96` |

Both archive SHA256 sidecars verified successfully. Evidence:
`/tmp/controller-msrv188.log`, `/tmp/controller-source-build188.log`,
`/tmp/controller-source-package.json`, `/tmp/controller-binary-package.json`,
`/tmp/controller-release-archive-smoke.log`, `/tmp/controller-license-negative.log`,
`/tmp/controller-native-features.log`, `/tmp/controller-bundled-features.log`,
`/tmp/controller-release-dynamic.log`, `/tmp/controller-cargo-package-locked.log`.
