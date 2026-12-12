#!/usr/bin/env python3
"""Compare native key/value decoders with actual Kafka 4.3.1/3.6.2 classes."""
import argparse
import base64
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--kafka-home", type=Path, required=True)
    parser.add_argument("--legacy-home", type=Path, required=True)
    parser.add_argument("--export-corpus", type=Path)
    parser.add_argument("--keep", action="store_true")
    args = parser.parse_args()
    binary = args.binary.resolve()
    fixtures = Path(__file__).resolve().parent
    root = Path(tempfile.mkdtemp(prefix="kafka-builtin-decoder-"))
    print("binary sha256:", hashlib.sha256(binary.read_bytes()).hexdigest(), flush=True)

    def run(command):
        result = subprocess.run(list(map(str, command)), capture_output=True, text=True, timeout=60)
        assert result.returncode == 0, (command, result.stdout, result.stderr)
        return result.stdout

    try:
        combined = {"fixtures": [], "oracle_artifacts": {}}
        for home, klass, tool in [(args.kafka_home, "BuiltinDecoderOracle", "org.apache.kafka.tools.DumpLogSegments"),
                                  (args.legacy_home, "BuiltinDecoderLegacyOracle", "kafka.tools.DumpLogSegments")]:
            classpath = str(root) + os.pathsep + str(home.resolve() / "libs" / "*")
            run(["javac", "-proc:none", "-cp", classpath, "-d", root, fixtures / (klass + ".java")])
            path = root / (klass + ".json")
            print(run(["java", "-Xmx256m", "-cp", classpath, klass, path]), end="", flush=True)
            corpus = json.loads(path.read_text())
            for jar in sorted((home / "libs").glob("kafka-*.jar")):
                if jar.name.startswith(("kafka-clients-", "kafka-tools-", "kafka_2.13-")):
                    combined["oracle_artifacts"][jar.name] = hashlib.sha256(jar.read_bytes()).hexdigest()
            log = root / "00000000000000000000.log"
            for case in corpus["fixtures"]:
                log.write_bytes(base64.b64decode(case["bytes"]))
                options = ["--files", str(log), "--key-decoder-class", case["key_decoder"],
                           "--value-decoder-class", case["value_decoder"], "--skip-record-metadata"]
                native = subprocess.run([str(binary), "dump-log", *options], capture_output=True, text=True, timeout=30)
                original = subprocess.run(["java", "-Xmx256m", "-cp", classpath, tool, *options], capture_output=True, text=True, timeout=60)
                assert "panicked at" not in native.stderr, (case["name"], native.stderr)
                if case["error"]:
                    assert native.returncode != 0 and original.returncode != 0, (case, native, original)
                else:
                    assert native.returncode == 0 and original.returncode == 0, (case, native, original)
                    actual = [line.split("key: ", 1)[1] for line in native.stdout.splitlines() if line.startswith("| key: ")]
                    assert actual == [value.removeprefix("key: ") for value in case["expected"]], (case, actual)
                    if case.get("raw_array"):
                        assert "key: [B@" in original.stdout and "payload: [B@" in original.stdout, original.stdout
                    else:
                        actual = [line.removeprefix("| ") for line in original.stdout.splitlines() if line.startswith("| ")]
                        expected_original = []
                        for value in case["expected"]:
                            key, payload = value.removeprefix("key: ").split(" payload: ", 1)
                            visible = " ".join(part for part in ["key: " + key if key != "null" else "", "payload: " + payload if payload != "null" else ""] if part)
                            if visible:
                                expected_original.append(visible)
                        assert actual == expected_original, (case, actual)
                for kind, result in [("native", native), ("original", original)]:
                    (root / f"{case['name']}-{kind}.txt").write_text(result.stdout + result.stderr)
                case["oracle"] = corpus["oracle"]
                combined["fixtures"].append(case)
                print("CHECK", case["name"], flush=True)
        if args.export_corpus:
            args.export_corpus.write_text(json.dumps(combined, indent=2) + "\n")
        print("PASS", len(combined["fixtures"]), "official builtin decoder cases", flush=True)
    finally:
        if args.keep:
            print("evidence directory:", root, flush=True)
        else:
            shutil.rmtree(root)


if __name__ == "__main__":
    main()
