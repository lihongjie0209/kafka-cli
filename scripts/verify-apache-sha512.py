#!/usr/bin/env python3
"""Verify Apache grouped or GNU SHA512 sidecars before extracting CI oracles."""
import argparse
import hashlib
from pathlib import Path
import re
import tempfile
import unittest

def expected_digest(text):
    grouped = text.split(":", 1)[1] if ":" in text else text
    compact = "".join(grouped.split())
    if re.fullmatch(r"[0-9a-fA-F]{128}", compact):
        return compact.lower()
    standard = re.fullmatch(r"\s*([0-9a-fA-F]{128})\s+\*?[^\r\n]+\s*", text)
    if standard:
        return standard[1].lower()
    raise ValueError("expected exactly one complete SHA512 digest")

def verify(archive, sidecar):
    expected = expected_digest(sidecar.read_text(encoding="ascii"))
    with archive.open("rb") as stream:
        actual = hashlib.file_digest(stream, "sha512").hexdigest()
    if actual != expected:
        raise ValueError(f"SHA512 mismatch for {archive.name}: expected {expected}, got {actual}")
    print(f"SHA512 verified: {archive.name} {actual}")

class ChecksumTests(unittest.TestCase):
    def test_apache_grouped_digest(self):
        value = hashlib.sha512(b"fixture").hexdigest()
        groups = [value[index:index+8].upper() for index in range(0, 128, 8)]
        self.assertEqual(expected_digest("kafka.tgz: " + " \n ".join(groups)), value)

    def test_gnu_digest(self):
        value = hashlib.sha512(b"fixture").hexdigest()
        self.assertEqual(expected_digest(value + "  kafka.tgz\n"), value)

    def test_missing_truncated_or_ambiguous_digest(self):
        for text in ("", "a" * 127, "g" * 128, "a" * 256, "archive: " + "a" * 127):
            with self.subTest(text=text[:20]), self.assertRaises(ValueError):
                expected_digest(text)

    def test_archive_mismatch_is_rejected(self):
        with tempfile.TemporaryDirectory() as directory:
            archive = Path(directory) / "fixture.tgz"
            sidecar = Path(directory) / "fixture.sha512"
            archive.write_bytes(b"changed archive")
            sidecar.write_text(hashlib.sha512(b"original archive").hexdigest())
            with self.assertRaisesRegex(ValueError, "SHA512 mismatch"):
                verify(archive, sidecar)

if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path, nargs="?")
    parser.add_argument("sidecar", type=Path, nargs="?")
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        unittest.main(argv=[__file__])
    else:
        if args.archive is None or args.sidecar is None:
            parser.error("archive and sidecar are required")
        verify(args.archive, args.sidecar)
