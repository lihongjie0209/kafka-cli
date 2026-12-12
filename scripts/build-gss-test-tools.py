#!/usr/bin/env python3
"""Build only KDC fixture tools from an existing, verified static MIT build.

Not a product build step. No download, system installation, kinit or daemon.
Run after Cargo finishes using the selected build tree.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess

if not __debug__:
    raise RuntimeError("GSS tool provenance verification requires Python assertions enabled")

ROOT = Path(__file__).resolve().parents[1]
LIBRARIES = ("gssapi_krb5", "krb5", "k5crypto", "com_err", "krb5support")


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--build-root", required=True, type=Path,
                        help="existing krb5-src OUT_DIR/build")
    parser.add_argument("--prefix", required=True, type=Path,
                        help="fixture tool prefix, beneath this worktree's target/")
    parser.add_argument("--source-archive", required=True, type=Path)
    args = parser.parse_args()
    build = args.build_root.resolve()
    prefix = args.prefix.resolve()
    assert prefix.is_relative_to(ROOT / "target"), "never install in system paths"
    assert build.is_relative_to(ROOT / "target"), "use this worktree's existing Cargo build"
    assert (build / "config.status").is_file()
    assert str(ROOT / "vendor/krb5-src/krb5/src") in (build / "config.status").read_text()
    assert "#define STATIC_PLUGINS 1" in (build / "include/autoconf.h").read_text()
    subprocess.run(["python3", "-B", str(ROOT / "scripts/verify-gss-source.py"),
                    str(args.source_archive.resolve())], check=True)
    archives = {name: build.parent / "install/lib" / f"lib{name}.a"
                for name in LIBRARIES}
    before = {name: digest(path) for name, path in archives.items()}
    # No configure, no second MIT library build, no install target. DB2 and ss
    # are additional test-only support archives; production GSS archives stay frozen.
    targets = (("util/ss", "all"), ("plugins/kdb/db2", "all"),
               ("kadmin/cli", "getdate.o"), ("kadmin/dbutil", "kdb5_util"),
               ("kadmin/cli", "kadmin.local"), ("kdc", "krb5kdc"))
    env = dict(os.environ)
    env.pop("MAKEFLAGS", None)
    env.pop("CARGO_MAKEFLAGS", None)
    env["LC_ALL"] = "C"
    for directory, target in targets:
        if directory == "kadmin/dbutil":
            # Upstream kdb5_util and libkadm5srv both have a tentative
            # master_keyblock definition. GCC 10+ defaults to -fno-common;
            # compile only the new test main object with legacy C common
            # semantics, leaving every installed production archive frozen.
            (build / directory / "kdb5_util.o").unlink(missing_ok=True)
            subprocess.run(["make", "-j2", "-C", str(build / directory),
                            "CFLAGS=-fPIC -fcommon", "kdb5_util.o"],
                           check=True, env=env)
        subprocess.run(["make", "-j2", "-C", str(build / directory), target],
                       check=True, env=env)
    assert before == {name: digest(path) for name, path in archives.items()}, "production MIT archives changed"
    destination = prefix / "sbin"
    destination.mkdir(parents=True, exist_ok=True)
    binaries = {}
    for relative in ("kdc/krb5kdc", "kadmin/dbutil/kdb5_util", "kadmin/cli/kadmin.local"):
        source = build / relative
        target = destination / source.name
        shutil.copy2(source, target)
        elf = subprocess.run(["readelf", "-d", str(target)], check=True,
                             capture_output=True, text=True).stdout
        for line in elf.splitlines():
            if "NEEDED" in line:
                assert not any(name in line for name in (*LIBRARIES, "kdb5", "kadm5", "gssrpc", "db2")), line
        binaries[source.name] = {"sha256": digest(target), "dynamic_section": elf}
    proof = {"source": "MIT Kerberos 1.22.3, same authenticated vendored tree",
             "source_sha256": "fe90af8441ad9fa9b064b8e53077cefb782a96f8a68276b031dc54af1789ff0b",
             "production_archives_unchanged": before, "static_db2": True,
             "tools": binaries, "scope": "test-only tools, not shipped or invoked by product"}
    (prefix / "provenance.json").write_text(json.dumps(proof, indent=2) + "\n")
    print(f"PASS existing static MIT fixture tools: {prefix}")


if __name__ == "__main__":
    main()
