#!/usr/bin/env python3
"""Verify generated static Cyrus/MIT artifacts without credentials or a KDC."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

if not __debug__:
    raise RuntimeError("static GSS verification requires Python assertions enabled")

ROOT = Path(__file__).resolve().parents[2]
MIT_LIBRARIES = ("gssapi_krb5", "krb5", "k5crypto", "com_err", "krb5support")


def run(args, **kwargs):
    return subprocess.run([str(arg) for arg in args], check=True,
                          capture_output=True, text=True, **kwargs).stdout


def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def require_single_definition(symbols, symbol, origin):
    count = len(re.findall(rf"\b{re.escape(symbol)}$", symbols, re.M))
    if count != 1:
        hint = "; retain the ELF symbol table before this check (stripped is not proof of one instance)" if count == 0 else ""
        raise AssertionError(f"{origin}: expected exactly one definition of {symbol}, observed {count}{hint}")


def run_target_probe(runner, probe, cache, **kwargs):
    return run([*runner, probe, cache], timeout=30, **kwargs)


def parse_args(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--mit-root", required=True, type=Path)
    parser.add_argument("--sasl-root", required=True, type=Path)
    parser.add_argument("--sasl-config", required=True, type=Path)
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--proof", required=True, type=Path)
    parser.add_argument("--static", action="store_true", dest="static_link",
                        help="link the tiny target probe with -static (e.g. musl)")
    parser.add_argument("--runner", nargs=argparse.REMAINDER, default=[],
                        help="target argv prefix; place last, e.g. --runner qemu-aarch64-static -L SYSROOT")
    tokens = list(sys.argv[1:] if argv is None else argv)
    if "--runner" in tokens:
        index = tokens.index("--runner")
        runner = tokens[index + 1:]
        if not runner:
            parser.error("--runner requires an executable argv prefix")
        result = parser.parse_args(tokens[:index])
        result.runner = runner
        return result
    return parser.parse_args(tokens)


def main():
    args = parse_args()
    config = args.sasl_config.read_text()
    assert re.search(r"^#define STATIC_GSSAPIV2\b", config, re.M)
    for macro in ("DO_DLOPEN", "TRY_DLOPEN_WHEN_STATIC"):
        assert not re.search(rf"^#define {macro}\b", config, re.M), macro
    sasl_archive = args.sasl_root / "lib/libsasl2.a"
    undefined = run(["nm", "-u", sasl_archive])
    assert not re.search(r"^\s*U\s+(?:dlopen|dlsym|dlclose)$", undefined, re.M)
    defined = run(["nm", "--defined-only", sasl_archive])
    assert "gssapiv2_client_plug_init" in defined
    assert "_sasl_static_plugins" in defined
    for archive in [sasl_archive, *(args.mit_root / f"lib/lib{name}.a"
                                    for name in MIT_LIBRARIES)]:
        assert archive.is_file() and archive.stat().st_size
    for directory in (args.mit_root / "lib", args.sasl_root / "lib"):
        assert not list(directory.glob("*.so*")), "shared MIT/Cyrus artifact present"
    needed = run(["readelf", "-d", args.binary])
    assert not re.search(r"NEEDED.*(?:sasl|gssapi|krb5|k5crypto|com_err)", needed)
    binary_symbols = run(["nm", "--defined-only", args.binary])
    for symbol in ("gss_init_sec_context", "krb5_init_context",
                   "gssapiv2_client_plug_init"):
        require_single_definition(binary_symbols, symbol, "binary")
    mit_symbols = run(["nm", "--defined-only", args.mit_root / "lib/libgssapi_krb5.a"])
    for symbol in ("gss_acquire_cred_from", "gss_store_cred_into"):
        require_single_definition(mit_symbols, symbol, "MIT archive")
    with tempfile.TemporaryDirectory(prefix="kafka-static-gss-") as directory:
        temporary = Path(directory)
        probe = temporary / "probe"
        run([os.environ.get("CC", "cc"), "-std=c11", "-Wall", "-Wextra", "-Werror",
             *(["-static"] if args.static_link else []),
             "-I", args.mit_root / "include", "-I", args.sasl_root / "include",
             ROOT / "tests/fixtures/gss_static_probe.c", "-o", probe,
             "-L", args.sasl_root / "lib", "-L", args.mit_root / "lib",
             "-Wl,--start-group", "-lsasl2",
             *(f"-l{name}" for name in MIT_LIBRARIES), "-Wl,--end-group",
             "-lresolv", "-ldl", "-lpthread"])
        probe_dynamic = run(["readelf", "-d", probe])
        if args.static_link:
            assert "NEEDED" not in probe_dynamic
            assert "INTERP" not in run(["readelf", "--program-headers", probe])
        # A loadable SASL_PATH trap would leave a marker if dynamically opened.
        trap = temporary / "trap.c"
        trap.write_text('#include <stdio.h>\n#include <stdlib.h>\n'
                        '__attribute__((constructor)) static void trap(void) {'
                        'FILE *f=fopen(getenv("GSS_PROBE_MARKER"),"w");'
                        'if(f){fputs("loaded",f);fclose(f);}}\n')
        run([os.environ.get("CC", "cc"), "-shared", "-fPIC", trap,
             "-o", temporary / "libgssapiv2.so"])
        marker = temporary / "unexpected-plugin-loaded"
        constructor = temporary / "constructor-marker"
        destructor = temporary / "destructor-marker"
        env = dict(os.environ, SASL_PATH=str(temporary),
                   GSS_PROBE_MARKER=str(marker), KRB5_CONFIG="/dev/null",
                   GSS_PROBE_CONSTRUCTOR_MARKER=str(constructor),
                   GSS_PROBE_DESTRUCTOR_MARKER=str(destructor))
        output = run_target_probe(args.runner, probe,
                                  "FILE:" + str(temporary / "absent-cache"), env=env)
        assert not marker.exists(), "Cyrus loaded a dynamic plugin"
        assert "PASS one static Cyrus GSSAPI plugin" in output
        assert "PASS constructor, snprintf positional and SPNEGO OID" in output
        assert constructor.read_text() == "constructor\n"
        assert destructor.read_text() == "destructor\n"
        assert not (temporary / "absent-cache").exists()
        proof = {"scope": "static dependency and local API probe, no KDC/handshake",
                 "binary_sha256": sha(args.binary), "plugin_output": output,
                 "runner": args.runner,
                 "static_probe": args.static_link,
                 "compiler": os.environ.get("CC", "cc"),
                 "probe_dynamic_section": probe_dynamic,
                 "probe_source_sha256": sha(ROOT / "tests/fixtures/gss_static_probe.c"),
                 "validated_cross_cache": {
                     "krb5_cv_attr_constructor_destructor": "yes,yes",
                     "ac_cv_printf_positional": "yes",
                     "ac_cv_gssapi_supports_spnego": "yes"},
                 "sasl_config_sha256": sha(args.sasl_config),
                 "sasl_archive_sha256": sha(sasl_archive),
                 "mit_archives": {name: sha(args.mit_root / f"lib/lib{name}.a")
                                  for name in MIT_LIBRARIES},
                 "needed": needed, "dynamic_sasl_plugin_loaded": False}
    args.proof.parent.mkdir(parents=True, exist_ok=True)
    args.proof.write_text(json.dumps(proof, indent=2) + "\n")
    print("PASS static Cyrus/MIT ABI, plugin table and local credential API probe")


if __name__ == "__main__":
    main()
