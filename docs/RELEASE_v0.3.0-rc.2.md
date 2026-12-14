# v0.3.0-rc.2 — native capability verification candidate

This is a prerelease, not a replacement for v0.2.1 stable. The v0.3.0-rc.1 tag
is retained as a failed verification candidate; it was not published because
quality gates correctly blocked it. No existing tag has been moved.

The native capability additions are described in `docs/RELEASE_v0.3.0-rc.1.md`.
This candidate adds the following targeted verification fixes:

- Legacy storage differential tests explicitly distinguish Kafka4.3 defaults
  from the current4.4 catalog while keeping all historical live observations.
- Connect authorization fixtures use separate native and Java credential syntax
  for the same identity; JAAS rejection and zero-side-effect assertions remain.
- Feature-enabled strict import/item lints are corrected without logic changes.
- Release builds explicitly retain symbol tables: Zig0.15.2 otherwise turns
  Rust1.88's strip-debug request into full stripping. The exact-one MIT/provider
  symbol checks remain mandatory; zero, duplicate and stripped evidence fail.
- Failed cross-builds retain non-credential diagnostics for review.

Publication still requires complete quality checks, GNU/x86_64-musl/aarch64-musl
packages, real KDC checks, license/alias/hash verification and an actual Rust1.88
release build of the extracted source archive. A pushed tag is not a successful
release. Candidate-specific CI results take precedence over local checkpoints.

Assets include complete source and SHA256 sidecars. GNU builds do not promise
old-glibc compatibility; ARM QEMU results are not physical ARM acceptance.
GSS cancellation bounds caller waiting, not forced interruption of blocking C.
The documented OAuth one-second-session limit is unchanged. Arbitrary Java
plugins, Java workload processes and JVM sensors are not native runtime features.
