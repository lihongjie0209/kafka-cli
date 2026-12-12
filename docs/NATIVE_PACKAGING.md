# Native delivery artifacts

The supported delivery is a native binary archive plus a complete source
archive. `publish = false` intentionally blocks crates.io publication while local
dependency patches are necessary. Cargo's normalized `.crate` removes local
`[patch]` entries and excludes nested vendor packages even when include patterns
name them. `cargo package --list --locked` is useful for inspection; its output is
not the supported patched source delivery and must not be advertised as such.

## Create archives

Commit the source changes first. Source archives use `git archive HEAD`, retaining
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
