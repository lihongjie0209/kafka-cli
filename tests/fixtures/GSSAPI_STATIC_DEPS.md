# Static GSS dependency and license evidence

## Scope and authenticated source

`native-gssapi = ["rdkafka/gssapi-vendored"]` is optional and **off by default**.
Existing root dependencies and the existing `bundled` feature are retained.
This dependency prototype is not a claim of a completed native credential
provider, broker authentication, or RFC4752 exchange. Those have separate
foundation/SDK/KDC fixtures. No kinit or credential acquisition from a KDC is
performed by these checks.

The Apache-2.0 krb5-src 0.3.4 wrapper now embeds the complete maintained MIT
Kerberos **1.22.3** source, replacing its old 1.19.2 tree. MIT C files are
unchanged. Source SHA-256:
`fe90af8441ad9fa9b064b8e53077cefb782a96f8a68276b031dc54af1789ff0b`.
An isolated mode-0700 GNUPGHOME returned VALIDSIG for full fingerprint
`C4493CB739F4A89F9852CBC20CBA08575F8372DF`, compared with the fingerprints on
[MIT's official distribution page](https://kerberos.org/dist/).
Public key, detached signature, provenance and wrapper changes are retained
under `vendor/krb5-src/`. No global keyring is modified.

`scripts/verify-gss-source.py ARCHIVE` repeats signature/full-fingerprint/SHA
verification and checks all **4,598** retained upstream files byte for byte,
including executable bits and symlinks. It fails for missing, changed or extra
source files. The original signed archive is a development input, not a second
runtime library. Wrapper Apache licensing does not replace MIT's full notices.

## One static ABI

Cyrus SASL 2.1.28 is compiled with `--enable-static --disable-shared
--disable-staticdlopen`. Actual generated config defines `STATIC_GSSAPIV2` and
leaves `DO_DLOPEN`/`TRY_DLOPEN_WHEN_STATIC` undefined. Its static plugin table
registers GSSAPI; the archive has no undefined dlopen/dlsym/dlclose references.
MIT uses static PIC archives, builtin crypto and no host keyutils dependency.

The single link chain is:

```text
static sasl2 -> static gssapi_krb5 -> static krb5 / k5crypto / com_err / krb5support
```

Rust direct extern declarations share these symbols and must not add a dynamic
GSS wrapper. sasl2-sys forwards `DEP_SASL2_KRB5_ROOT`,
`DEP_SASL2_KRB5_INCLUDE` and `DEP_SASL2_KRB5_LIB` to its direct dependents for
C glue, using exactly the same MIT install root. GNU platform support libraries
such as resolv/pthread/dl remain platform linkage, not another GSS implementation.
This disables **Cyrus's** dynamic plugin loader, not every optional MIT plugin
facility or every dlopen use elsewhere in the application.

## Actual GNU/MSRV checks

At dependency checkpoint `03684f1`, Rust **1.88.0** GNU default+native-gssapi
and bundled+native-gssapi each passed actual `cargo build --locked` and
`cargo check --locked`, sequentially in one existing target with JOBS=2,
DEV_DEBUG=0 and TEST_DEBUG=0. A prior Rust 1.96.0 native feature check also
passed. No musl build, release profile, tag or publication was performed.

The native static probe passed for both real Rust 1.88 binaries:

| Features | Binary SHA-256 |
|---|---|
| native-gssapi | `b89719a6463a68dd6f57a30e425014c90b3c365fa33b068cb36184e9a149acf3` |
| bundled,native-gssapi | `7416aff0cf21e47889e125a77d7802abf3a2e1c7753b64c3b999d215bc6ba986` |

`tests/fixtures/verify_gss_static.py` checks generated flags, archives, symbol
definitions and ELF NEEDED entries; neither binary directly links a dynamic
Cyrus/MIT library. The C probe actually lists exactly one GSSAPI plugin,
creates/initializes/reads/destroys a MEMORY cache, imports/releases a GSS name,
and rejects a nonexistent explicit FILE cache. It holds an empty private MEMORY
client keytab to prevent MIT's otherwise implicit default-keytab fallback. A
loadable SASL_PATH trap leaves no marker. No KDC is needed for this probe.

After merging the parent's C/SDK glue `b3c7f79` at merge `3b0df2e`, a fresh
incremental Rust 1.88 default+native-gssapi check also passed. The actual build
defines `WITH_SASL_CYRUS=1`; the newly compiled rdkafka_sasl_cyrus.o contains the
explicit provider/acquisition/installation branches. Object SHA-256:
`3aaf6b29c823725b5395f179928bb19d217532f49c6b5ee3c19a2f683389db89`.
This is compilation evidence for setprop/lease/no-kinit wiring, not an assertion
that the two earlier frozen binaries execute that later product code.

```sh
CARGO_TARGET_DIR=TARGET CARGO_BUILD_JOBS=2 CARGO_PROFILE_DEV_DEBUG=0 \
  CARGO_PROFILE_TEST_DEBUG=0 cargo +1.88.0 build --locked --features native-gssapi
# Repeat check, then build/check with --features bundled,native-gssapi.
python3 -B tests/fixtures/verify_gss_static.py \
  --mit-root MIT_INSTALL_ROOT --sasl-root SASL_INSTALL_ROOT \
  --sasl-config SASL_BUILD/config.h --binary TARGET/debug/kafka --proof PROOF.json
```

## License and package closure

Full Cyrus COPYING, including the required Carnegie Mellon acknowledgment,
and all **1,390 lines** of MIT NOTICE are retained. GSSAPI and other component
license files, CC-BY-SA-3.0 documentation legal code, GPLv3 build-support text
and the generated Bison parser's additional permission are supplied as well.
The full upstream source retains the individual copyright/exception headers.
No MIT or Cyrus component is relabeled as Apache-2.0 merely because its Rust
wrapper uses that license.
Historical MIT SIPB permission headers in util/et and util/ss are separate from
the aggregate NOTICE. They are mandatory binary inventory entries as well;
the collector recognizes `*-copyright.h`, not just copyright-name prefixes.

`scripts/package-native.py` requires these source assets and copies complete
embedded notices into selected binary packages. Its inventory has separate
embedded-component entries, in addition to wrapper metadata. Both
`scripts/test-gss-packaging.py` and its `--features bundled,native-gssapi` run
passed; they compare full supplied texts and require missing MIT NOTICE to fail.
The normal/build dependency closure includes target-specific edges and excludes
dev-only packages, as before; it is not a claim that every listed file is linked.

The newly introduced duct dependency is locked to API-compatible
shared_child **1.0.1**. The newer 1.1.2 default timeout chain would add sigchld
0.2.5, whose crate omits license text. Unused timeout functionality is avoided
instead of inventing a missing license. The package helper still rejects any
other dependency lacking supplied or explicitly reviewed full text.

## Same-source KDC fixture tools

The production Cargo `binaries` feature remains unchanged and is not enabled.
After Cargo exits, the following developer helper reuses the existing MIT build
tree and its static archives to build only additional test support and three
tools. It does not configure another MIT tree, download, install system files,
start a daemon or execute kinit:

```sh
python3 -B scripts/build-gss-test-tools.py --build-root MIT_BUILD_ROOT \
  --prefix TARGET/evidence/gss-test-tools --source-archive SIGNED_ARCHIVE.tar.gz
```

The output has `sbin/krb5kdc`, `sbin/kdb5_util` and `sbin/kadmin.local` for the
KDC fixture's `--mit-prefix`, plus a provenance manifest. The helper verifies
the authenticated source again, checks static DB2 configuration and asserts
the five installed production MIT archives remain byte-identical. These test
tools are not part of the delivered native CLI or its binary package.
With modern GCC, the test-only kdb5_util main object uses `-fcommon` for its
upstream tentative master_keyblock definition shared with libkadm5srv. No source
patch or production GSS archive rebuild is used to resolve that static-tool
link issue; the helper verifies the production archive hashes remain unchanged.
The helper actually completed with exit 0 against the existing Rust 1.88 MIT
build tree. Generated tool SHA-256 values (also in the local provenance file):

| Tool | SHA-256 |
|---|---|
| krb5kdc | `baf80ec9fab533aef38815bb671b02303c170d55d77e9e5afc2be540875eee09` |
| kdb5_util | `97bf90fb4f4c1a1f403702520cfd06603c3988430f78a509f08d283e3af42d25` |
| kadmin.local | `b0f715cb90c504d48aa105d6be606676ffe0b2e1b3c3236bc52c6473a54141d7` |

No KDC service was started by this dependency/tool verification.

## Enabled-adapter and archive freeze

After adapter/context merges `e5abaa6`/`a397502`, source checkpoint
`f65cceb556bac8eede924a4bfa3a04deef159981` passed incremental Rust 1.88
native-gssapi check/build (default mode). Its fresh binary SHA-256 is
`bb483f73b15363a4f1405bdfed2a6958870237d3803df5e0fab200572cb6dd0b`;
the same static ABI/plugin/API probe passed on this binary. This does not
claim protocol wiring that was still pending at that checkpoint, or a live
KDC/broker authentication result owned by the separate integration fixture.

Local audit archives, not published releases, were actually created and read
back. The source archive retains unchanged complete wrapper trees (4,617
krb5-src files and 547 sasl2-sys files), and its embedded MIT source passed the
same 4,598-file signature/SHA/byte verification after unpacking. Every binary
license inventory hash and full MIT/Cyrus text was read back and compared,
along with the exact fresh binary hash above.

| Local audit artifact | SHA-256 |
|---|---|
| source archive, revision f65cceb | `86c558843f17a80859fa9e9133eaa997a66dd6677b452db36493700995bf6b2c` |
| binary archive, native-gssapi | `ce6ffb723b78b3f8d9645f02403446c6b6e86455952a2ef9ee9d0b132a0af5bd` |

The binary audit above checked the then-enumerated license files. A follow-up
inspection found that the old collector omitted historical SIPB permission
headers (always present in the complete source archive). The collector and
mandatory text checks now explicitly include both headers; the earlier binary
archive hash is not evidence of this subsequent closure correction.

## Cross-build plan, not local cross evidence

Future CI must select a target compiler/ar via `CC_<target_with_underscores>`
and `AR_<target_with_underscores>`, set Cargo's matching target linker, and use
the existing cross OpenSSL/curl setup. The wrapper supplies Autoconf build/host
triples. Constructor/destructor, regcomp and printf-positional configure cache
answers must be verified for that target/runner, rather than copied blindly
from GNU. Static resolv availability and target ABI layouts also need checking.
An actual target binary must pass ELF/plugin/ABI checks and a runnable KDC
fixture under the chosen runner before cross support is called verified.
No global cross configuration or CI job is changed by this work.

The wrappers now forward target CC/AR/RANLIB to configure/make child processes,
with original-target spelling preferred over underscored spelling, then plain
fallbacks. The change is tested using
standalone Rust 1.88 std-only configuration tests; it is not a new MIT/Cyrus
native build or musl acceptance. Constructor/printf/SPNEGO cache answers remain
explicit caller inputs. Existing static library flags and the one-instance
link chain are unchanged.

For a target probe, `verify_gss_static.py` accepts an explicit argv prefix as its
last option, for example `--runner qemu-aarch64-static -L TARGET_SYSROOT`.
Only the compiled target probe receives this prefix; nm/readelf and the compiler
remain host commands. CC must name the target compiler wrapper executable.
The proof records runner argv, and no shell reparses the tokens. This enables
future emulated verification; no local musl run is claimed here.

The same tiny C probe now validates CI's three configure answers at runtime:
constructor and destructor write distinct markers (the script checks both after
process exit), positional snprintf is called through a volatile function pointer
to prevent constant folding, and gss_indicate_mechs must include the SPNEGO OID.
Only after those checks does the proof record `validated_cross_cache` with
`yes,yes`/`yes`/`yes`. The wrappers still do not seed those environment values.
`--static` links the probe with `-static` and requires no ELF INTERP or NEEDED.
Its target compiler and include/lib roots remain explicit; no host paths are
added. Both the existing GNU invocation and GNU `--static --runner /usr/bin/env
--` invocation passed against the existing MIT/Cyrus archives and frozen
`0589cd2f6be33312479ac91c6f34a3f29fd6e2e1833d95a1e4e1af7ced9cda5e`
CLI binary. These are tiny GNU probe runs, not new library builds or musl tests;
both musl architectures remain pending remote execution of this same probe.
