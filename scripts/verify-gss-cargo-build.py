#!/usr/bin/env python3
"""Verify the GSS archives selected by one Cargo JSON build, including cross runs."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shlex
import shutil
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]


def package_name(package_id):
    base, _, fragment = package_id.partition("#")
    if "@" in fragment:
        return fragment.split("@", 1)[0]
    return base.rstrip("/").rsplit("/", 1)[-1]


def selected_outputs(messages, binary, build_root):
    """Use build-script-executed records, not newest cache directory guesses."""
    selected = {"krb5-src": set(), "sasl2-sys": set()}
    artifact = None
    finished = False
    total = 0
    with Path(messages).open() as stream:
        for line in stream:
            total += len(line)
            if len(line) > 2 * 1024 * 1024 or total > 128 * 1024 * 1024:
                raise ValueError("Cargo build messages exceed their size limit")
            if not line.strip():
                continue
            event = json.loads(line)
            if finished:
                raise ValueError("Cargo records continue after build-finished")
            if event.get("reason") == "build-finished":
                if event.get("success") is not True:
                    raise ValueError("Cargo build did not finish successfully")
                finished = True
                continue
            name = package_name(event.get("package_id", ""))
            if event.get("reason") == "build-script-executed" and name in selected:
                directory = Path(event["out_dir"]).resolve()
                if directory.is_relative_to(build_root):
                    selected[name].add(directory)
            if event.get("reason") == "compiler-artifact" and event.get("executable"):
                if Path(event["executable"]).resolve() == binary:
                    if event.get("target", {}).get("name") != "kafka" or event["target"].get("kind") != ["bin"]:
                        raise ValueError("selected executable is not the Kafka CLI binary")
                    if "native-gssapi" not in event.get("features", []):
                        raise ValueError("binary was not built with native-gssapi")
                    artifact = event
    if not finished:
        raise ValueError("Cargo records lack a successful build-finished marker")
    if artifact is None or any(len(paths) != 1 for paths in selected.values()):
        raise ValueError("Cargo records do not identify one binary and one target MIT/Cyrus build")
    return {name: next(iter(paths)) for name, paths in selected.items()}, artifact


def configured_compiler(config):
    values = re.findall(r"^CC=(.*)$", config.read_text(), re.M)
    if not values:
        raise ValueError("MIT config.log does not identify its target compiler")
    words = shlex.split(values[-1])
    if len(words) != 1:
        raise ValueError("target compiler must be one executable wrapper path")
    compiler = shutil.which(words[0])
    if compiler is None:
        raise ValueError("configured target compiler is unavailable")
    return compiler


def sha(path):
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(block)
    return digest.hexdigest()


def parse_args(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--messages", required=True, type=Path)
    parser.add_argument("--target", required=True)
    parser.add_argument("--target-dir", type=Path, default=Path(os.environ.get("CARGO_TARGET_DIR", "target")))
    parser.add_argument("--profile", default="release")
    parser.add_argument("--host-build", action="store_true", help="Cargo omitted --target; ELF machine validation still applies")
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--proof", required=True, type=Path)
    parser.add_argument("--static", action="store_true")
    parser.add_argument("--require-bundled", action="store_true")
    parser.add_argument("--runner", nargs=argparse.REMAINDER, default=[])
    tokens = list(sys.argv[1:] if argv is None else argv)
    if "--runner" in tokens:
        index = tokens.index("--runner")
        if index + 1 == len(tokens):
            parser.error("--runner requires an executable argv prefix")
        args = parser.parse_args(tokens[:index])
        args.runner = tokens[index + 1:]
        return args
    return parser.parse_args(tokens)


def main():
    args = parse_args()
    binary = args.binary.resolve(strict=True)
    target_root = args.target_dir if args.host_build else args.target_dir / args.target
    build_root = (target_root / args.profile / "build").resolve()
    outputs, artifact = selected_outputs(args.messages, binary, build_root)
    if args.require_bundled and "bundled" not in artifact.get("features", []):
        raise ValueError("binary was not built with bundled")
    mit = outputs["krb5-src"]
    sasl = outputs["sasl2-sys"]
    config_log = mit / "build/config.log"
    compiler = configured_compiler(config_log)
    machine = {"x86_64": "Advanced Micro Devices X86-64", "aarch64": "AArch64"}.get(args.target.split("-", 1)[0])
    if machine is None:
        raise ValueError("no reviewed ELF machine mapping for this target")
    files = [binary, sasl / "install/lib/libsasl2.a"] + [
        mit / f"install/lib/lib{name}.a" for name in
        ("gssapi_krb5", "krb5", "k5crypto", "com_err", "krb5support")]
    for path in files:
        headers = subprocess.run(["readelf", "--file-header", str(path)], check=True,
                                 capture_output=True, text=True).stdout
        machines = re.findall(r"^\s*Machine:\s*(.*?)\s*$", headers, re.M)
        if not machines or any(value != machine for value in machines):
            raise ValueError("binary/archive contains an unexpected target machine")
    if args.static:
        program = subprocess.run(["readelf", "--program-headers", str(binary)], check=True,
                                 capture_output=True, text=True).stdout
        dynamic = subprocess.run(["readelf", "--dynamic", str(binary)], check=True,
                                 capture_output=True, text=True).stdout
        if "INTERP" in program or "NEEDED" in dynamic:
            raise ValueError("musl binary has a dynamic interpreter or dependency")
    proof = args.proof.resolve()
    proof.parent.mkdir(parents=True, exist_ok=True)
    for name, directory in outputs.items():
        log = directory / ("build/config.log" if name == "krb5-src" else "sasl2/config.log")
        shutil.copyfile(log, proof.parent / f"{name}-config.log")
    command = [sys.executable, str(ROOT / "tests/fixtures/verify_gss_static.py"),
               "--mit-root", str(mit / "install"), "--sasl-root", str(sasl / "install"),
               "--sasl-config", str(sasl / "sasl2/config.h"), "--binary", str(binary),
               "--proof", str(proof.with_name(proof.stem + "-runtime.json"))]
    if args.static:
        command.append("--static")
    if args.runner:
        command.extend(["--runner", *args.runner])
    subprocess.run(command, check=True, env=dict(os.environ, CC=compiler))
    proof.write_text(json.dumps({"target": args.target, "machine": machine,
                                "binary_sha256": sha(binary), "features": artifact["features"],
                                "profile": artifact["profile"], "compiler": compiler,
                                "mit_root": str(mit / "install"), "mit_build_root": str(mit / "build"),
                                "sasl_root": str(sasl / "install"),
                                "runner": args.runner, "archives": {str(p): sha(p) for p in files[1:]}},
                               indent=2) + "\n")


if __name__ == "__main__":
    main()
