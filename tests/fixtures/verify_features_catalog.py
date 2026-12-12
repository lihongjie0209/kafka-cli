#!/usr/bin/env python3
"""Real FeatureCommand catalog differential; Java/Python are test-only oracles."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess
import tempfile


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--kafka43-home", type=Path, required=True)
    parser.add_argument("--kafka44-home", type=Path, required=True)
    parser.add_argument("--export-corpus", type=Path)
    args = parser.parse_args()
    root = Path(tempfile.mkdtemp(prefix="kafka-features-catalog-"))
    corpus = []

    def run(command, label, success=True):
        result = subprocess.run(list(map(str, command)), capture_output=True, text=True, timeout=60)
        (root / (label + ".log")).write_text(result.stdout + result.stderr)
        assert (result.returncode == 0) == success, (label, result.stdout, result.stderr)
        assert "panicked at" not in result.stderr
        return result.stdout

    def java(home, arguments, label, success=True):
        return run(["java", "-cp", home / "libs" / "*",
                    "org.apache.kafka.tools.FeatureCommand", *arguments], label, success)

    def native(arguments, label, success=True):
        text = run([args.binary.resolve(), "--output", "json", "features", *arguments], label, success)
        return json.loads(text)["data"] if success else None

    def check(home, arguments, label):
        expected = java(home, arguments, label + "-java")
        actual = native(arguments, label + "-rust")
        if arguments[0] == "version-mapping":
            rows = []
            for line in expected.splitlines():
                match = re.fullmatch(r"([\w.]+)=(-?\d+)(?: \(([^)]+)\))?", line)
                assert match, (label, line)
                rows.append(dict(feature=match[1], level=int(match[2]), release_version=match[3]))
        else:
            rows = []
            for line in expected.splitlines():
                match = re.fullmatch(r"([\w.]+)=(-?\d+)(?: \(([^)]+)\))? (has no dependencies\.|requires:)", line)
                if match:
                    rows.append(dict(feature=match[1], level=int(match[2]), dependency=None,
                                     dependency_level=None, dependency_release=match[3]))
                else:
                    dependency = re.fullmatch(r"\s+([\w.]+)=(-?\d+)(?: \(([^)]+)\))?", line)
                    assert dependency and rows, (label, line)
                    rows[-1].update(dependency=dependency[1], dependency_level=int(dependency[2]),
                                    dependency_release=dependency[3])
        assert actual == rows, (label, actual, rows)
        corpus.append(dict(arguments=arguments, data=rows, oracle=home.name))
        print("PASS", label, flush=True)

    releases = ["3.3-IV3", "3.4-IV0", "3.5-IV0", "3.5-IV1", "3.5-IV2",
                "3.6-IV0", "3.6-IV1", "3.6-IV2", "3.7-IV0", "3.7-IV1", "3.7-IV2",
                "3.7-IV3", "3.7-IV4", "3.8-IV0", "3.9-IV0", "4.0-IV0", "4.0-IV1",
                "4.0-IV2", "4.0-IV3", "4.1-IV0", "4.1-IV1", "4.2-IV0", "4.2-IV1", "4.3-IV0",
                "3.7", "3.7.2", "3.7-IV2.foo", "4.3"]
    check(args.kafka43_home, ["version-mapping"], "43-default")
    for release in releases:
        check(args.kafka43_home, ["version-mapping", "--release-version", release], "43-" + release)
    for release in ["4.4-IV0", "4.4-IV1", "4.4-IV2", "4.4", "4.4.0", "4.5-IV0"]:
        check(args.kafka44_home, ["version-mapping", "--release-version", release], "44-" + release)
    for name, maximum in [("kraft.version", 1), ("transaction.version", 2), ("group.version", 1),
                          ("eligible.leader.replicas.version", 1), ("share.version", 1), ("streams.version", 1),
                          ("metadata.version", 31)]:
        for level in range(7 if name == "metadata.version" else 0, maximum + 1):
            check(args.kafka43_home, ["feature-dependencies", "--feature", f"{name}={level}"], f"43-{name}-{level}")
    for feature in ["share.version=2", "metadata.version=32", "metadata.version=33", "metadata.version=34"]:
        check(args.kafka44_home, ["feature-dependencies", "--feature", feature], "44-" + feature)
    check(args.kafka43_home, ["feature-dependencies", "--feature", "streams.version=1", "--feature",
                            "kraft.version=0", "--feature", "streams.version=1"], "ordered-repeated")
    for index, arguments in enumerate([
        ["version-mapping", "--release-version", "4.5"],
        ["version-mapping", "--release-version", "unknown"],
        *[["feature-dependencies", "--feature", value] for value in
          ["unknown=1", "group.version=2", "streams.version=-1", "share.version=3", "metadata.version=35", "bad"]],
    ]):
        java(args.kafka44_home, arguments, f"negative-{index}-java", False)
        native(arguments, f"negative-{index}-rust", False)
    # Deliberate catalog evolution: the old experimental release has share1;
    # the real 4.4 release has share2. Never claim these outputs are identical.
    old_experimental = java(args.kafka43_home, ["version-mapping", "--release-version", "4.4-IV0"], "43-experimental-31")
    new_default = java(args.kafka44_home, ["version-mapping"], "44-default-33")
    assert "share.version=1\n" in old_experimental and "metadata.version=31 " in old_experimental
    assert "share.version=2\n" in new_default and "metadata.version=33 " in new_default
    summary = dict(binary_sha256=hashlib.sha256(args.binary.read_bytes()).hexdigest(),
                   comparisons=len(corpus), negative_cases=8, corpus=corpus,
                   scopes={"4.3.1": "production metadata 7..30; experimental dependency 31",
                           "4.4.0": "production metadata 31..33; explicitly requested experimental 34",
                           "native_default": "4.3-IV0 (30), intentionally not the 4.4.0 default"},
                   oracle_homes=[str(args.kafka43_home.resolve()), str(args.kafka44_home.resolve())])
    (root / "summary.json").write_text(json.dumps(summary, indent=2) + "\n")
    if args.export_corpus:
        args.export_corpus.write_text(json.dumps(corpus, indent=2) + "\n")
    print("evidence directory:", root, flush=True)


if __name__ == "__main__":
    main()
