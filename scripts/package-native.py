#!/usr/bin/env python3
"""Create native delivery archives; this never publishes a registry crate."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile
import tomllib

if not __debug__:
    raise RuntimeError("archive validation requires Python assertions enabled")


ROOT = Path(__file__).resolve().parent.parent
REQUIRED = (
    "vendor/rdkafka/Cargo.toml", "vendor/rdkafka/src/lib.rs", "vendor/rdkafka/LICENSE",
    "vendor/rdkafka/KAFKA_CLI_PATCH.md", "vendor/rdkafka/config-security.patch",
    "vendor/java-properties/Cargo.toml", "vendor/java-properties/src/lib.rs",
    "vendor/java-properties/LICENSE", "vendor/java-properties/KAFKA_CLI_PATCH.md",
    "vendor/java-properties/unicode-surrogates.patch", "vendor/krafka/tls-memory.patch",
    "Cargo.toml", "Cargo.lock", "LICENSE", "NOTICE", "src/offline_schemas.json",
    "src/gssapi/renew.c", "src/gssapi/renew.h", "examples/gssapi_acceptance_probe.rs",
    "src/perf_locale_data.json.gz", "src/perf_locale_data.LICENSE",
    "src/jdk_charsets.json", "tests/fixtures/JDK_CHARSETS.md",
    "tests/fixtures/NOTICE.offline", "tests/fixtures/APACHE-2.0.txt",
    "vendor/krafka/Cargo.toml", "vendor/krafka/src/lib.rs",
    "vendor/krafka/KAFKA_CLI_PATCH.md", "vendor/krafka/LICENSE-MIT",
    "vendor/krafka/LICENSE-APACHE", "vendor/rdkafka-sys/Cargo.toml",
    "vendor/rdkafka-sys/src/lib.rs", "vendor/rdkafka-sys/src/bindings.rs",
    "vendor/rdkafka-sys/build.rs", "vendor/rdkafka-sys/LICENSE-MIT",
    "vendor/rdkafka-sys/KAFKA_CLI_PATCH.md",
    "vendor/rdkafka-sys/librdkafka/CMakeLists.txt",
    "vendor/rdkafka-sys/librdkafka/LICENSE",
    "vendor/rdkafka-sys/librdkafka/LICENSES.txt",
    "licenses/package-overrides.json",
    "vendor/krb5-src/Cargo.toml", "vendor/krb5-src/build.rs",
    "vendor/krb5-src/build_support/target_env.rs",
    "vendor/krb5-src/KAFKA_CLI_PATCH.md", "vendor/krb5-src/MAINTAINER-KEY.asc",
    "vendor/krb5-src/krb5-1.22.3.tar.gz.asc", "vendor/krb5-src/krb5/NOTICE",
    "vendor/krb5-src/krb5/src/configure",
    "vendor/krb5-src/krb5/src/lib/gssapi/LICENSE",
    "vendor/krb5-src/LICENSE-CC-BY-SA-3.0.txt",
    "vendor/krb5-src/LICENSE-GPL-3.0.txt", "vendor/krb5-src/NOTICE-BUILD-SUPPORT.txt",
    "vendor/sasl2-sys/Cargo.toml", "vendor/sasl2-sys/build.rs",
    "vendor/sasl2-sys/build_support/target_env.rs",
    "vendor/sasl2-sys/KAFKA_CLI_PATCH.md", "vendor/sasl2-sys/sasl2/COPYING",
    "vendor/sasl2-sys/sasl2/lib/staticopen.h",
    "vendor/sasl2-sys/LICENSE-GPL-3.0.txt", "vendor/sasl2-sys/NOTICE-BUILD-SUPPORT.txt",
)


def run(command, **kwargs):
    return subprocess.run(command, check=True, text=True, **kwargs)


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def checksum(path):
    value = digest(path)
    sidecar = path.with_name(path.name + ".sha256")
    sidecar.write_text(f"{value}  {path.name}\n")
    return {"archive": str(path), "sha256": value, "checksum": str(sidecar)}


def required(root):
    for name in REQUIRED:
        assert (root / name).is_file() and (root / name).stat().st_size > 0, f"missing/empty delivery file: {name}"
    manifest = tomllib.loads((root / "Cargo.toml").read_text())
    assert manifest["package"].get("publish") is False
    for patch in manifest["patch"]["crates-io"].values():
        path = (root / patch["path"]).resolve()
        assert path.is_relative_to(root.resolve()), "patch escapes source archive"
        dependency = tomllib.loads((path / "Cargo.toml").read_text())
        assert (path / dependency.get("lib", {}).get("path", "src/lib.rs")).is_file()
        build = dependency["package"].get("build", False)
        if isinstance(build, str):
            assert (path / build).is_file(), f"missing build target: {path / build}"


def licenses(package, features):
    command = ["cargo", "metadata", "--locked", "--format-version", "1"]
    if features:
        command += ["--features", features]
    metadata = json.loads(run(command, cwd=ROOT, capture_output=True).stdout)
    nodes = {node["id"]: node for node in metadata["resolve"]["nodes"]}
    selected = set()
    pending = [metadata["resolve"]["root"]]
    while pending:
        package_id = pending.pop()
        if package_id in selected:
            continue
        selected.add(package_id)
        pending.extend(dep["pkg"] for dep in nodes[package_id]["deps"]
                       if any(kind["kind"] != "dev" for kind in dep["dep_kinds"]))
    destination = package / "THIRD_PARTY_LICENSES"
    overrides = json.loads((ROOT / "licenses/package-overrides.json").read_text())
    inventory = []
    for dependency in sorted(metadata["packages"], key=lambda p: (p["name"], p["version"])):
        if dependency["name"] == "kafka-cli" or dependency["id"] not in selected:
            continue
        source = Path(dependency["manifest_path"]).parent
        name = f'{dependency["name"]}-{dependency["version"]}'
        files = []
        for path in source.rglob("*"):
            license_name = path.name.upper()
            if not path.is_file() or not (
                license_name.startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE", "COPYRIGHT"))
                or license_name.endswith(("_LICENSE", "_LICENCE", "_COPYRIGHT"))
                or license_name.endswith(("-COPYRIGHT.H", "_COPYRIGHT.H"))
            ):
                continue
            assert path.resolve().is_relative_to(source.resolve()), f"license symlink escapes {name}"
            relative = path.relative_to(source)
            target = destination / name / relative
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(path, target)
            files.append({"path": str(target.relative_to(package)), "sha256": digest(target)})
        license_file = dependency.get("license_file")
        if license_file:
            path = source / license_file
            assert path.resolve().is_relative_to(source.resolve())
            target = destination / name / path.relative_to(source)
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(path, target)
            if not any(row["path"] == str(target.relative_to(package)) for row in files):
                files.append({"path": str(target.relative_to(package)), "sha256": digest(target)})
        reviewed = None
        if not files and name in overrides:
            reviewed = overrides[name]
            assert reviewed["license_choice"] in dependency["license"]
            vcs = json.loads((source / ".cargo_vcs_info.json").read_text())
            assert vcs["git"]["sha1"] == reviewed["upstream_commit"], f"reviewed license commit changed for {name}"
            for entry in reviewed["files"]:
                assert Path(entry["name"]).name == entry["name"]
                path = (ROOT / entry["source"]).resolve()
                assert path.is_relative_to(ROOT) and path.is_file() and path.stat().st_size > 0
                assert digest(path) == entry["sha256"], f"reviewed license digest changed for {name}"
                target = destination / name / entry["name"]
                target.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(path, target)
                files.append({"path": str(target.relative_to(package)), "sha256": digest(target)})
        assert files and all((package / row["path"]).stat().st_size > 0 for row in files), f"no supplied/reviewed license text for {name}; review before delivery"
        inventory.append({"name": dependency["name"], "version": dependency["version"],
                          "license": dependency.get("license"), "repository": dependency.get("repository"), "files": files, "reviewed_override": reviewed})
    schema = destination / "apache-kafka-schemas"
    schema.mkdir(parents=True)
    for name in ("NOTICE.offline", "APACHE-2.0.txt"):
        shutil.copyfile(ROOT / "tests/fixtures" / name, schema / name)
    locale_license = destination / "native-date-data" / "LICENSE"
    locale_license.parent.mkdir(parents=True)
    shutil.copyfile(ROOT / "src/perf_locale_data.LICENSE", locale_license)
    inventory.append({"name": "native-date-data", "version": "CLDR43-tzdb2026a",
                      "license": "Unicode-DFS-2016 AND LicenseRef-Public-Domain",
                      "files": [{"path": str(locale_license.relative_to(package)),
                                 "sha256": digest(locale_license)}]})
    charset = destination / "native-charset-data"
    charset.mkdir(parents=True)
    for source, name in ((ROOT / "LICENSE", "LICENSE"),
                         (ROOT / "tests/fixtures/JDK_CHARSETS.md", "NOTICE.md")):
        shutil.copyfile(source, charset / name)
    inventory.append({"name": "native-charset-data", "version": "JDK21-public-API-facts",
                      "license": "Apache-2.0", "files": [
                          {"path": str(path.relative_to(package)), "sha256": digest(path)}
                          for path in sorted(charset.iterdir())]})
    (destination / "inventory.json").write_text(json.dumps({
        "features": features or "default/native", "scope": "normal/build dependency closure, including target-specific edges; dev-only packages excluded",
        "packages": inventory,
        "embedded_components": gss_license_components(package, inventory),
    }, indent=2) + "\n")


def gss_license_components(package, inventory):
    """Cargo's Apache wrapper metadata does not license the embedded C trees."""
    packages = {row["name"]: row for row in inventory}
    components = []
    definitions = (
        ("krb5-src", "MIT Kerberos", "1.22.3",
         "LicenseRef-MIT-Kerberos-NOTICE; documentation CC-BY-SA-3.0",
         ("krb5/NOTICE", "krb5/src/lib/gssapi/LICENSE", "LICENSE-CC-BY-SA-3.0.txt",
          "krb5/src/util/et/mit-sipb-copyright.h",
          "krb5/src/util/ss/mit-sipb-copyright.h",
          "LICENSE-GPL-3.0.txt", "NOTICE-BUILD-SUPPORT.txt"),
         "fe90af8441ad9fa9b064b8e53077cefb782a96f8a68276b031dc54af1789ff0b"),
        ("sasl2-sys", "Cyrus SASL", "2.1.28", "LicenseRef-Cyrus-SASL-COPYING; retained subcomponent notices",
         ("sasl2/COPYING", "sasl2/dlcompat-20010505/APPLE_LICENSE",
          "LICENSE-GPL-3.0.txt", "NOTICE-BUILD-SUPPORT.txt"), None),
    )
    for wrapper, name, version, license_name, required_names, source_sha in definitions:
        if wrapper not in packages:
            continue
        row = packages[wrapper]
        root = Path("THIRD_PARTY_LICENSES") / f'{wrapper}-{row["version"]}'
        required_files = []
        for filename in required_names:
            relative = root / filename
            assert any(entry["path"] == str(relative) for entry in row["files"]), relative
            assert (package / relative).is_file(), relative
            required_files.append({"path": str(relative), "sha256": digest(package / relative)})
        components.append({"name": name, "version": version, "wrapper": wrapper,
                           "license": license_name, "source_sha256": source_sha,
                           "files": required_files,
                           "scope": "embedded native component; wrapper Apache-2.0 is separate"})
    return components


def source_archive(args):
    version = tomllib.loads((ROOT / "Cargo.toml").read_text())["package"]["version"]
    assert version == args.version
    name = f"kafka-cli-v{version}-source"
    output = args.output.resolve()
    output.parent.mkdir(parents=True, exist_ok=True)
    run(["git", "archive", "--format=tar.gz", f"--prefix={name}/", f"--output={output}", args.revision], cwd=ROOT)
    with tempfile.TemporaryDirectory(prefix="kafka-source-audit-") as directory:
        root = unpack(output, Path(directory))
        required(root)
        assert tomllib.loads((root / "Cargo.toml").read_text())["package"]["version"] == args.version
    result = checksum(output)
    result["revision"] = run(["git", "rev-parse", args.revision], cwd=ROOT, capture_output=True).stdout.strip()
    print(json.dumps(result))


def binary_archive(args):
    name = f"kafka-cli-v{args.version}-{args.target}"
    binary = args.binary.resolve()
    runner = [args.runner] if args.runner else []
    assert run([*runner, binary, "--version"], capture_output=True).stdout.strip() == f"kafka {args.version}"
    output = args.output.resolve()
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="kafka-binary-package-") as directory:
        package = Path(directory) / name
        package.mkdir()
        shutil.copy2(binary, package / "kafka")
        for filename in ("README.md", "Cargo.toml", "LICENSE", "NOTICE"):
            shutil.copyfile(ROOT / filename, package / filename)
        shutil.copyfile(ROOT / "scripts/install-aliases.sh", package / "install-aliases.sh")
        (package / "docs").mkdir()
        shutil.copyfile(ROOT / "docs/NATIVE_PACKAGING.md", package / "docs/NATIVE_PACKAGING.md")
        licenses(package, args.features)
        with tarfile.open(output, "w:gz") as archive:
            archive.add(package, arcname=name)
    print(json.dumps(checksum(output)))


def unpack(archive, destination):
    with tarfile.open(archive, "r:gz") as stream:
        stream.extractall(destination, filter="data")
    entries = list(destination.iterdir())
    assert len(entries) == 1 and entries[0].is_dir(), "archive must contain one package directory"
    return entries[0]


def verify_source(args):
    with tempfile.TemporaryDirectory(prefix="kafka-source-verify-") as directory:
        root = unpack(args.archive.resolve(), Path(directory))
        required(root)
        cargo = ["cargo"] + ([f"+{args.toolchain}"] if args.toolchain else [])
        rustc = ["rustc"] + ([f"+{args.toolchain}"] if args.toolchain else [])
        host = next(line.split(": ", 1)[1] for line in run([*rustc, "-vV"], capture_output=True).stdout.splitlines() if line.startswith("host: "))
        assert host.endswith("-linux-gnu"), "local source verification is glibc-only"
        features = ["--features", args.features] if args.features else []
        metadata = json.loads(run([*cargo, "metadata", "--locked", "--format-version", "1", *features], cwd=root, capture_output=True).stdout)
        for package in metadata["packages"]:
            if package["source"] is None:
                assert Path(package["manifest_path"]).resolve().is_relative_to(root.resolve()), "workspace-external path dependency"
        env = dict(os.environ)
        env.setdefault("CARGO_TARGET_DIR", str(Path(directory) / "target"))
        env["CARGO_TARGET_DIR"] = str(Path(env["CARGO_TARGET_DIR"]).resolve())
        run([*cargo, "build", "--release", "--locked", "--target", host, *features], cwd=root, env=env)
        binary = Path(env["CARGO_TARGET_DIR"]).resolve() / host / "release/kafka"
        run([binary, "--version"])
        run([binary, "--help"], stdout=subprocess.DEVNULL)
        print(f"PASS standalone source metadata/build/smoke: {host}; toolchain={args.toolchain or 'default'}; features={args.features or 'native'}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="action", required=True)
    source = sub.add_parser("source")
    source.add_argument("--version", required=True)
    source.add_argument("--output", required=True, type=Path)
    source.add_argument("--revision", default="HEAD", help="committed source revision; default HEAD")
    source.set_defaults(function=source_archive)
    binary = sub.add_parser("binary")
    binary.add_argument("--version", required=True)
    binary.add_argument("--output", required=True, type=Path)
    binary.add_argument("--binary", required=True, type=Path)
    binary.add_argument("--target", required=True)
    binary.add_argument("--features", default="bundled")
    binary.add_argument("--runner", help="optional executable runner, e.g. qemu-aarch64-static")
    binary.set_defaults(function=binary_archive)
    verify = sub.add_parser("verify-source")
    verify.add_argument("archive", type=Path)
    verify.add_argument("--features", default="bundled", help="empty string selects default/native")
    verify.add_argument("--toolchain")
    verify.set_defaults(function=verify_source)
    args = parser.parse_args()
    args.function(args)


if __name__ == "__main__":
    main()
