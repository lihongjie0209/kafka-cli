#!/usr/bin/env python3
"""Verify MIT's signed source and the complete vendored source tree, offline."""
import argparse
import hashlib
from pathlib import Path
import subprocess
import tarfile
import tempfile

if not __debug__:
    raise RuntimeError("GSS source verification requires Python assertions enabled")

ROOT = Path(__file__).resolve().parents[1]
VENDOR = ROOT / "vendor/krb5-src"
FINGERPRINT = "C4493CB739F4A89F9852CBC20CBA08575F8372DF"
SOURCE_SHA256 = "fe90af8441ad9fa9b064b8e53077cefb782a96f8a68276b031dc54af1789ff0b"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path, help="official krb5-1.22.3.tar.gz")
    args = parser.parse_args()
    assert hashlib.sha256(args.archive.read_bytes()).hexdigest() == SOURCE_SHA256
    with tempfile.TemporaryDirectory(prefix="kafka-krb5-pgp-") as directory:
        home = Path(directory)
        home.chmod(0o700)
        command = ["gpg", "--no-options", "--homedir", str(home), "--batch"]
        subprocess.run([*command, "--import", str(VENDOR / "MAINTAINER-KEY.asc")],
                       check=True, capture_output=True)
        verified = subprocess.run(
            [*command, "--status-fd", "1", "--verify",
             str(VENDOR / "krb5-1.22.3.tar.gz.asc"), str(args.archive.resolve())],
            check=True, capture_output=True, text=True)
        assert any(line.startswith("[GNUPG:] VALIDSIG " + FINGERPRINT + " ")
                   for line in verified.stdout.splitlines()), verified.stdout
    seen = set()
    with tarfile.open(args.archive, "r:gz") as stream:
        for entry in stream:
            parts = Path(entry.name).parts
            assert parts[0] == "krb5-1.22.3" and ".." not in parts
            relative = Path(*parts[1:])
            target = VENDOR / "krb5" / relative
            if entry.isfile():
                assert target.is_file() and not target.is_symlink(), relative
                assert target.read_bytes() == stream.extractfile(entry).read(), relative
                assert target.stat().st_mode & 0o111 == entry.mode & 0o111, relative
                seen.add(relative)
            elif entry.issym():
                assert target.is_symlink() and str(target.readlink()) == entry.linkname
                seen.add(relative)
            else:
                assert entry.isdir(), entry.name
    actual = {path.relative_to(VENDOR / "krb5")
              for path in (VENDOR / "krb5").rglob("*")
              if path.is_file() or path.is_symlink()}
    assert seen == actual, (seen - actual, actual - seen)
    print(f"PASS full fingerprint/signature/SHA-256 and {len(seen)} unchanged MIT source files")


if __name__ == "__main__":
    main()
