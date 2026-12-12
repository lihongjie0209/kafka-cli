#!/usr/bin/env python3
"""Actual Kafka 4.4 StorageTool catalog, binary reader and broker acceptance."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

sys.dont_write_bytecode = True
from native_broker_fixture import BrokerFixture


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--kafka-home", type=Path, required=True)
    parser.add_argument("--export-corpus", type=Path)
    parser.add_argument("--keep", action="store_true")
    args = parser.parse_args()
    binary, home = args.binary.resolve(), args.kafka_home.resolve()
    root = Path(tempfile.mkdtemp(prefix="kafka-storage-44-"))
    classpath = str(root) + os.pathsep + str(home / "libs" / "*")
    java = ["java", "-Xms16m", "-Xmx128m", "-XX:ActiveProcessorCount=2", "-cp", classpath]
    corpus = {"oracle": "Kafka 4.4.0 actual StorageTool", "mappings": [], "dependencies": []}
    corpus["oracle_artifacts"] = {name: hashlib.sha256((home / "libs" / name).read_bytes()).hexdigest()
        for name in ["kafka_2.13-4.4.0.jar", "kafka-server-common-4.4.0.jar", "kafka-metadata-4.4.0.jar", "kafka-clients-4.4.0.jar"]}
    passed = False

    def run(label, command, success=True):
        result = subprocess.run(list(map(str, command)), capture_output=True, text=True, timeout=60)
        (root / (label + ".log")).write_text(result.stdout + result.stderr)
        assert (result.returncode == 0) == success, (label, result.stdout, result.stderr)
        assert "panicked at" not in result.stderr
        return result.stdout

    try:
        print("binary sha256:", hashlib.sha256(binary.read_bytes()).hexdigest(), flush=True)
        for release in [None, "3.9-IV0", "4.3-IV0", "4.4-IV0", "4.4-IV1", "4.4-IV2", "4.4", "4.4.0", "4.5-IV0"]:
            command = ["version-mapping"] + ([] if release is None else ["--release-version", release])
            name = "mapping-" + str(release)
            expected = run(name + "-java", [*java, "kafka.tools.StorageTool", *command])
            actual = run(name + "-rust", [binary, "storage", *command])
            assert actual == expected, (release, actual, expected)
            corpus["mappings"].append({"release": release, "output": expected})
            print("PASS mapping", release, flush=True)
        for name, levels in [("metadata.version", range(7, 35)), ("kraft.version", range(2)),
                             ("transaction.version", range(3)), ("group.version", range(2)),
                             ("eligible.leader.replicas.version", range(2)), ("share.version", range(3)),
                             ("streams.version", range(2))]:
            for level in levels:
                feature = f"{name}={level}"
                command = ["feature-dependencies", "--feature", feature]
                expected = run(feature + "-java", [*java, "kafka.tools.StorageTool", *command])
                actual = run(feature + "-rust", [binary, "storage", *command])
                assert actual == expected, (feature, actual, expected)
                corpus["dependencies"].append({"feature": feature, "output": expected})
            print("PASS dependencies", name, flush=True)
        for command in [["version-mapping", "--release-version", "4.5-IV1"],
                        ["feature-dependencies", "--feature", "share.version=3"],
                        ["feature-dependencies", "--feature", "metadata.version=35"]]:
            run("invalid-java-" + command[-1], [*java, "kafka.tools.StorageTool", *command], False)
            run("invalid-rust-" + command[-1], [binary, "storage", *command], False)
        reader = Path(__file__).with_name("Storage44Reader.java")
        run("compile-reader", ["javac", "-proc:none", "-cp", classpath, "-d", root, reader])
        for release, level in [("4.4-IV0", 31), ("4.4-IV1", 32), ("4.4-IV2", 33)]:
            extra = ("num.network.threads=2\nnum.io.threads=2\n"
                     "metadata.log.max.record.bytes.between.snapshots=1\nmetadata.log.max.snapshot.interval.ms=1000\n")
            with BrokerFixture(binary, home, keep=args.keep, release_version=release, extra_properties=extra) as broker:
                actual = run(release + "-reader-rust", [*java, "Storage44Reader", broker.directories[0]])
                assert f"metadata.version={level}\n" in actual and "share.version=2\n" in actual
                official_data = root / (release + "-official")
                original = (broker.root / "server.properties").read_text()
                config = root / (release + ".properties")
                config.write_text(original.replace(str(broker.directories[0]), str(official_data)))
                run(release + "-official-format", [*java, "kafka.tools.StorageTool", "format", "--config", config,
                                                    "--cluster-id", "MkU3OEVBNTcwNTJENDM2Qk", "--release-version", release])
                expected = run(release + "-reader-java", [*java, "Storage44Reader", official_data])
                assert actual == expected, (release, actual, expected)
                topic = "storage44-" + str(level)
                broker.cli("create", "-b", broker.endpoint, "topics", "create", "--topic", topic,
                           "--partitions", "1", "--replication-factor", "1")
                broker.cli("produce", "-b", broker.endpoint, "produce", "--topic", topic, "--sync", input=b"storage44-live\n")
                _, consumed = broker.cli("consume", "-b", broker.endpoint, "consume", "--topic", topic,
                                         "--partition", "0", "--offset", "earliest", "--max-messages", "1", "--timeout-ms", "10000")
                assert "storage44-live" in consumed
                broker.java("official-describe", "org.apache.kafka.tools.TopicCommand", "--bootstrap-server", broker.endpoint,
                            "--describe", "--topic", topic)
                print("PASS actual bootstrap reader/official format/live broker", release, flush=True)
        for selector in [["--release-version", "4.5-IV0"], ["--feature", "metadata.version=34"]]:
            for implementation in ("rust", "java"):
                data = root / ("experimental-" + implementation + "-" + selector[0].removeprefix("--"))
                config = root / (data.name + ".properties")
                config.write_text(Path(__file__).with_name("offline-static.properties").read_text().replace("@DATA_DIR@", str(data)))
                command = ["format", "--config", config, "--cluster-id", "MkU3OEVBNTcwNTJENDM2Qk", *selector]
                run(data.name, [binary, "storage", *command] if implementation == "rust" else [*java, "kafka.tools.StorageTool", *command], False)
                assert not (data / "meta.properties").exists(), "experimental refusal left formatted state"
        if args.export_corpus:
            args.export_corpus.write_text(json.dumps(corpus, indent=2) + "\n")
        passed = True
        print("PASS storage 4.4 production 31..33; experimental34 refused without opt-in", flush=True)
    finally:
        if args.keep or not passed:
            print("evidence directory:", root, flush=True)
        else:
            shutil.rmtree(root)


if __name__ == "__main__":
    main()
