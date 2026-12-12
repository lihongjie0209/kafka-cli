# Maintained MIT Kerberos source replacement

This is the Apache-2.0 `krb5-src` 0.3.4 wrapper, crates.io SHA-256
`a04b2f0dfefd7b54af22d22768dc3ab1ed5e55e6d5ff6af3f619069aa17c0ba4`,
upstream wrapper commit `8474a36925d772ee7b5d3ebd8692a9c06c49921b`.
The wrapper version identifies the Rust build integration, **not** the MIT
library version. Its old MIT 1.19.2 tree has been replaced, in full, with
the signed maintained MIT Kerberos **1.22.3** release. No MIT C source patch
is applied. All upstream NOTICE, copyright, license and documentation files
are retained. `LICENSE` licenses the wrapper, not every embedded component.

## Source authentication

- Release: https://kerberos.org/dist/krb5/1.22/krb5-1.22.3.tar.gz
- Signature: the same URL plus `.asc`, retained alongside this file.
- SHA-256: `fe90af8441ad9fa9b064b8e53077cefb782a96f8a68276b031dc54af1789ff0b`.
- Maintainer fingerprint: `C4493CB739F4A89F9852CBC20CBA08575F8372DF`.
- Fingerprint authority: https://kerberos.org/dist/ (checked 2026-12-12).
- Actual isolated-GNUPGHOME verification returned GOODSIG and VALIDSIG for
  this full fingerprint. GPG's undefined web-of-trust warning is expected;
  identity was checked against the HTTPS distribution page, not a short ID.
- `MAINTAINER-KEY.asc` contains that exported public key. It conveys no trust
  in other keys. Never import it into a user's global keyring automatically.

To reproduce, download both files into a temporary directory, make a mode-0700
temporary GNUPGHOME, import the retained key, run `gpg --status-fd 1 --verify
krb5-1.22.3.tar.gz.asc krb5-1.22.3.tar.gz`, require the full VALIDSIG fingerprint
above, and compare SHA-256. Extract with one leading directory removed into
`krb5/`. Do not use the original crate's MIT tree. Retain the entire new tree.

## Wrapper changes

- Report include and lib directories in Cargo metadata in addition to root.
- Fail immediately on native configure failure as well as cross failure.
- Explicit builtin crypto and no Linux keyutils avoid accidental host-specific
  crypto/keyring dependencies. FILE and MEMORY caches remain upstream APIs.
- Build only the original wrapper's library subdirectories; no kinit is run.
- Static/PIC archives remain selected; shared MIT libraries are disabled.
- Correct obsolete BSD target cfg names in the wrapper's jobserver handling.
- For configure and make child processes only, map target-suffixed CC/AR/RANLIB
  to their plain command environment names. Precedence is the original target
  spelling (including hyphens), then its underscored spelling, then the plain
  variable. A present value wins, including an explicitly empty value.
  This also honors target-specific overrides for native builds. OsString values
  remain lossless, and unset tools remain inherited/unmodified. No global
  process environment is mutated, and no host include/library path is added.
  `build_support/target_env.rs` is intentionally self-contained in this wrapper.

Constructor (`yes,yes`), printf and Cyrus SPNEGO cross-cache answers belong to
explicit CI configuration and target verification, not unconditional wrapper
defaults. Existing build/host flags and MIT library/static feature choices are
unchanged. Std-only configuration tests run through
`python3 -B scripts/test-gss-wrapper-config.py`; they do not build native libs.

The checked-in Cargo.lock pins this new build-only `duct` dependency's
`shared_child` to API-compatible 1.0.1. The newer 1.1.2 default timeout feature
pulls `sigchld` 0.2.5, which supplies an MIT declaration but no license text.
No missing notice is invented: unused timeout support is avoided, 1.0.1's full
license is packaged, and the package helper continues to reject missing text.
Do not update this closure without rerunning the strict license check.

`sasl2-sys` consumes this single root and emits the static GSS/Kerberos link
chain. Rust direct extern declarations must resolve against that chain, never
a separately loaded system GSS implementation. The install directory is a
Cargo OUT_DIR, not a hardcoded system path. Cross builds must supply target
CC/AR and the configure cache answers documented in the build script; local
musl verification is deliberately not claimed.

## Licensing

Retain `krb5/NOTICE` in full (including every embedded component's notices),
`krb5/src/lib/gssapi/LICENSE`, all upstream copyright/license headers and the
wrapper `LICENSE`. The source documentation has its own CC-BY-SA-3.0 terms
identified in NOTICE; it is not relabeled Apache-2.0. Binary packaging must
include the full embedded notices, not only Cargo's wrapper license field.
