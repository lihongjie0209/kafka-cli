#!/usr/bin/env python3
"""Kafka 4.4 experimental opt-in: actual format/reader/production-broker oracle."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

from native_broker_fixture import BrokerFixture


def main(args):
    binary, home = Path(args.binary).resolve(), Path(args.kafka_home).resolve()
    root = Path(tempfile.mkdtemp(prefix="storage-unstable-"))
    jars = str(home / "libs" / "*")
    classpath = str(root) + os.pathsep + jars
    java = ["java", "-Xmx128m", "-XX:ActiveProcessorCount=2", "-cp", classpath]
    native_env = dict(os.environ, PATH="")
    native_env.pop("JAVA_HOME", None)
    passed = False

    def run(label, command, native=False):
        result = subprocess.run(list(map(str, command)), stdout=subprocess.PIPE,
                                stderr=subprocess.PIPE, env=native_env if native else None, timeout=45)
        (root / (label + ".stdout")).write_bytes(result.stdout)
        (root / (label + ".stderr")).write_bytes(result.stderr)
        return result

    def read(label, data):
        result = run(label, [*java, "Storage44Reader", data])
        assert result.returncode == 0, (label, result.stdout, result.stderr)
        return dict(line.split("=", 1) for line in result.stdout.decode().splitlines())

    try:
        sources = [Path(__file__).with_name(name) for name in ("Storage44Reader.java", "StorageUnstableCatalog.java")]
        subprocess.run(["javac", "-J-Xmx128m", "-proc:none", "-cp", jars, "-d", str(root),
                        *map(str, sources)], check=True, timeout=30)
        catalog = run("catalog", [*java, "StorageUnstableCatalog"])
        assert catalog.returncode == 0, catalog.stderr
        lines = [line.split("\t") for line in catalog.stdout.decode().splitlines()]
        assert lines[0] == ["metadata", "33", "4.4-IV2", "34", "4.5-IV0"], lines
        assert len(lines[1:]) == 6 and all(line[2] == line[3] for line in lines[1:]), lines
        corpus = {"oracle_artifacts": {path.name: hashlib.sha256(path.read_bytes()).hexdigest()
                  for path in (home / "libs").glob("*.jar") if path.name.startswith(("kafka_2.13-", "kafka-metadata-", "kafka-server-common-"))},
                  "catalog": lines, "cases": []}
        cases = [
            (None, ["--release-version", "4.5-IV0"], False),
            ("false", ["--feature", "metadata.version=34"], False),
            ("true", ["--release-version", "4.5-IV0"], True),
            ("true", ["--feature", "metadata.version=34"], True),
            ("true", [], True), ("TRUE ", ["--release-version", "4.4-IV2"], True),
            ("true", ["--feature", "metadata.version=7"], True),
            ("true", ["--feature", "metadata.version=35"], False),
            ("true", ["--release-version", "4.5-IV1"], False),
            ("yes", ["--release-version", "4.5-IV0"], False),
            ("", ["--release-version", "4.5-IV0"], False),
            ("false", ["--release-version", "4.4-IV2", "--feature", "test.feature.version=1"], False),
            ("true", ["--release-version", "4.5-IV0", "--feature", "test.feature.version=2"], False),
            ("true", ["--release-version", "4.5-IV0", "--feature", "share.version=3"], False),
            ("true", ["--release-version", "4.5-IV0", "--feature", "streams.version=2"], False),
            ("true", ["--release-version", "4.4-IV2", "--feature", "metadata.version=34"], False),
        ]
        if args.smoke:
            cases = [cases[index] for index in (0, 2, 4)]
        template = Path(__file__).with_name("offline-static.properties").read_text()
        for index, (enabled, selector, success) in enumerate(cases):
            outputs, features = {}, {}
            for implementation in ("java", "native"):
                label = f"case-{index}-{implementation}"
                data, config = root / label, root / (label + ".properties")
                text = template.replace("@DATA_DIR@", str(data))
                if enabled is not None:
                    text += "\nunstable.feature.versions.enable=" + enabled + "\n"
                config.write_text(text)
                options = ["format", "--config", config, "--cluster-id", "MkU3OEVBNTcwNTJENDM2Qk", *selector]
                result = run(label, [*java, "kafka.tools.StorageTool", *options] if implementation == "java"
                             else [binary, "storage", *options], native=implementation == "native")
                assert (result.returncode == 0) == success, (label, result.stdout, result.stderr)
                outputs[implementation] = result.returncode
                assert b"panicked at" not in result.stderr
                if success:
                    features[implementation] = read(label + "-reader", data)
                else:
                    assert not (data / "meta.properties").exists(), label
                    assert not (data / "bootstrap.checkpoint").exists(), label
                    if implementation == "native":
                        assert not data.exists(), "native preflight created misleading state"
            if success:
                assert features["native"] == features["java"], (selector, features)
            corpus["cases"].append({"enabled": enabled, "selector": selector,
                                     "success": success, "return_codes": outputs, "reader_features": features})
            print("PASS official/native format + actual BatchFileReader", index, enabled, selector, flush=True)
        # Public enum availability does not imply StorageTool CLI support.
        rejected = run("test-feature-dependencies", [*java, "kafka.tools.StorageTool", "feature-dependencies",
                       "--feature", "test.feature.version=2"])
        assert rejected.returncode != 0 and b"Unknown feature" in rejected.stdout + rejected.stderr
        if args.export_corpus:
            Path(args.export_corpus).write_text(json.dumps(corpus, indent=2) + "\n")
        with BrokerFixture(binary, home, args.keep, release_version="4.5-IV0",
                           extra_properties="unstable.feature.versions.enable=true\nnum.network.threads=2\nnum.io.threads=2\n") as broker:
            actual = read("broker-native-reader", broker.directories[0])
            assert actual["metadata.version"] == "34", actual
            broker.cli("create", "-b", broker.endpoint, "topics", "create", "--topic", "unstable-bootstrap-proof",
                       "--partitions", "1", "--replication-factor", "1")
            broker.cli("produce", "-b", broker.endpoint, "produce", "--topic", "unstable-bootstrap-proof",
                       "--sync", input=b"unstable34-live\n")
            _, value = broker.cli("consume", "-b", broker.endpoint, "consume", "--topic", "unstable-bootstrap-proof",
                                  "--partition", "0", "--offset", "0", "--max-messages", "1", "--timeout-ms", "10000")
            assert "unstable34-live" in value, value
            broker.java("official-topic", "org.apache.kafka.tools.TopicCommand", "--bootstrap-server", broker.endpoint,
                        "--describe", "--topic", "unstable-bootstrap-proof")
            print("PASS actual Kafka 4.4 broker starts Rust metadata34, produces/consumes", flush=True)
        passed = True
        print("PASS unstable native binary sha256", hashlib.sha256(binary.read_bytes()).hexdigest(), flush=True)
    finally:
        if args.keep or not passed:
            print("evidence directory:", root, flush=True)
        else:
            shutil.rmtree(root)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", required=True)
    parser.add_argument("--kafka-home", required=True)
    parser.add_argument("--export-corpus")
    parser.add_argument("--keep", action="store_true")
    parser.add_argument("--smoke", action="store_true", help="fresh-binary guard/release/default reader + broker samples")
    arguments = parser.parse_args()
    if arguments.smoke and arguments.export_corpus:
        parser.error("smoke checks cannot replace the full acceptance corpus")
    main(arguments)
