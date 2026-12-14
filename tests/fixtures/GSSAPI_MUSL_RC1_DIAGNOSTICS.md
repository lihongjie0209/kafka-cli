# RC1 musl exact-one symbol diagnostic

Read-only analysis of diagnostic run `49195348769`, source `a38edc8`.
Both jobs completed successfully as diagnostic collectors, not release
acceptance. Downloaded artifacts live under the controller worktree's
`target/evidence/rc1-musl-diagnostics` (not committed). No local musl build
or target execution was performed.

| Target | Artifact | ELF SHA256 | libgssapi_krb5.a SHA256 |
|---|---|---|---|
| x86_64 musl | 16710790628 | 76f2568def11e2c59dc55409941ca3ee91ac40fdda1f859349f4d97c6db32587 | 7473907a4598f9082ddc78f465d5bef240ef6cfa972804072046264a2358c6a0 |
| aarch64 musl | 16710467369 | 7657561290aaf02546067f99fc7be417f6f308295d64974f1c95a6e4d2097cdc | c53d020e2f5d6c4d3c3bd72ce7745d6d79e865fb9712bc24ff8ed68b9f9b3703 |

Both actual ELF files are statically linked and **stripped**. `readelf -S`
shows neither `.symtab` nor `.dynsym`. The collected nm-defined, nm-all and
readelf-symbols files are empty. Thus the actual visible definition count
for gss_init_sec_context, krb5_init_context and gssapiv2_client_plug_init
is **zero**, with no visible address or alias to compare. Each selected MIT
archive contains exactly one `T gss_init_sec_context` definition at object
offset zero. This is not evidence of multiple linked definitions, but neither
does an archive alone prove a singleton in the stripped final ELF.

The failure is not a symbol-name parser mismatch: the ELF symbol tables
required by that check were removed. The original rc1 package jobs
151336279401/151336279607 and quality jobs 151336280027/151336280001 all
failed the same exact-one check before runtime acceptance. The dependent
musl runtime job was skipped. GNU package success is separate evidence.

Relevant fixed upstream sources explain the stripping interaction:

- [Cargo Rust1.88 profiles.rs](https://github.com/rust-lang/cargo/blob/rust-1.88.0/src/cargo/core/profiles.rs#L912)
  defers unspecified strip and may strip existing standard-library debuginfo
  when no package requests debug info; explicit none is resolved separately.
- [Rust1.88 linker.rs](https://github.com/rust-lang/rust/blob/1.88.0/compiler/rustc_codegen_ssa/src/back/linker.rs#L735)
  emits `--strip-debug` for Strip::Debuginfo.
- [Zig0.15.2 main.zig](https://github.com/ziglang/zig/blob/0.15.2/src/main.zig#L2644)
  handles --strip-debug/-S and --strip-all/-s together, setting mod_opts.strip.
- [cargo-zigbuild0.23.0 zig.rs](https://github.com/rust-cross/cargo-zigbuild/blob/v0.23.0/src/zig.rs#L1649)
  supplies -g to prevent implicit stripping; it does not negate a later
  explicit strip request. No local linker invocation was reconstructed.

The minimal proposed build fix is explicit
`CARGO_PROFILE_RELEASE_STRIP=none`, retaining the final symbol table for the
existing strict check. Parent owns CI/release configuration and has applied
that change. A fresh actual release build must still show exactly one final
definition and pass real target runtime checks; this document does not claim
that unexecuted result or change the symbol requirement.

The fixture change only reports origin, symbol and observed count, with a
symbol-table retention hint for zero. It still rejects zero and multiple
definitions, including duplicate rows at the same address. It accepts one
global or local exact name as before, and does not accept renamed suffixes.
`PYTHONDONTWRITEBYTECODE=1 python3 tests/test_gss_static_symbols.py` passes
six pure tests; no ELF or archive is embedded in the repository.
