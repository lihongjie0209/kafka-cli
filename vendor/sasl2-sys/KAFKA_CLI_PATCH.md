# Static Cyrus GSSAPI integration

Unmodified crates.io `sasl2-sys` 0.1.22+2.1.28 source archive SHA-256:
`05f2a7f7efd9fc98b3a9033272df10709f5ee3fa0eabbd61a527a3a1ed6bd3c6`.
The bundled Cyrus SASL is 2.1.28; existing upstream wrapper patches in `patch/`
and all embedded source/license texts are retained.

Configure and make now receive target-specific CC/AR/RANLIB in their own command
environment. Original target spelling (including hyphens) takes precedence,
then underscored target spelling, then explicit plain fallback, including for
native builds. Unset values are not fabricated.
The wrapper does not mutate global environment, add host include/library paths,
change configure build/host flags, or seed constructor/printf/SPNEGO cache
answers. Those cross answers remain explicit CI inputs pending target evidence.
The small std-only selector is local to this vendor crate so independently
packaged sources do not depend on another wrapper's files. Configuration and
explicit-runner tests: `python3 -B scripts/test-gss-wrapper-config.py`.

Local build changes: re-export the same MIT root/include/lib as Cargo metadata
(`DEP_SASL2_KRB5_ROOT`, `DEP_SASL2_KRB5_INCLUDE`, `DEP_SASL2_KRB5_LIB`) for
direct dependent C glue, and explicitly pass `--disable-staticdlopen`, in addition to
upstream `--enable-static --disable-shared`. The generated `config.h` must have
`STATIC_GSSAPIV2` defined, with `DO_DLOPEN` and `TRY_DLOPEN_WHEN_STATIC`
undefined. `lib/staticopen.h` registers the linked GSSAPI client/server plugin;
`lib/dlopen.c` then has no compiled dynamic plugin loading branch. SASL_PATH
must not introduce a system plugin and a second MIT implementation.

The original `gssapi-vendored` link chain uses the single patched `krb5-src`
root: static gssapi_krb5, krb5, k5crypto, com_err, krb5support. Do not separately
link a dynamic GSS wrapper. This dependency feature alone does not install a
native credential provider or disable librdkafka's legacy kinit path; the root
feature is optional and off by default until that product wiring is complete.

The wrapper's Apache-2.0 `LICENSE` does not replace `sasl2/COPYING`. Retain that
full text and its required acknowledgment in source and binary distributions:

> This product includes software developed by Computing Services
> at Carnegie Mellon University (http://www.cmu.edu/computing/).

All other upstream license files remain under `sasl2/` and must be carried by
the package helper's embedded-component inventory.
