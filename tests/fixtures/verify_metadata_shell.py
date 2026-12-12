#!/usr/bin/env python3
"""Freeze/compare actual Kafka MetadataShell output for a real broker snapshot.

Java is an oracle only. The native executable is run with PATH empty to prove
that snapshot parsing and image queries have no Java/Python runtime dependency.
"""
import argparse
import base64
import hashlib
import json
from pathlib import Path
import os
import subprocess
import tempfile


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--kafka-home", type=Path, required=True)
    parser.add_argument("--snapshot", type=Path, required=True)
    parser.add_argument("--binary", type=Path)
    parser.add_argument("--export-corpus", type=Path)
    parser.add_argument("--snapshot-origin", default="caller-provided snapshot")
    parser.add_argument("--only-tree", action="store_true")
    args = parser.parse_args()
    home = args.kafka_home.resolve()
    snapshot = args.snapshot.resolve()
    commands = [
        ["ls", "/image"], ["tree", "/image"], ["find", "/image/features"],
        ["cat", "/image/features/metadataVersion"],
        ["cat", "/image/features/finalized_unknown"],
        ["cat", "/image/topics"], ["cat", "/missing"],
        ["tree", "/missing"], ["find", "/missing"], ["ls", "/missing"],
        ["ls", "/image/{features,topics}"], ["ls", "/image/*Ids"],
        ["ls", "/image/features/../topics/./byName"],
        ["cat", "/image/features/finalized_*"],
        ["ls", "/image/features/metadataVersion", "/image/topics"],
        ["find", "/image/{producerIds,features}"],
    ]
    if args.only_tree:
        commands = [["tree", "/image"]]
    corpus = {"oracle": "actual Apache Kafka 4.4.0 MetadataShell", "source_kind": "official-executable-oracle",
              "snapshot_origin": args.snapshot_origin,
              "snapshot_sha256": hashlib.sha256(snapshot.read_bytes()).hexdigest(),
              "snapshot_base64": base64.b64encode(snapshot.read_bytes()).decode(), "commands": [],
              "oracle_artifacts": {name: hashlib.sha256((home / "libs" / name).read_bytes()).hexdigest()
                                   for name in ["kafka-shell-4.4.0.jar", "kafka-metadata-4.4.0.jar"]}}
    with tempfile.TemporaryDirectory(prefix="kafka-metadata-shell-oracle-") as directory:
        root = Path(directory)
        logging = root / "log4j2.properties"
        logging.write_text("status=OFF\nname=MetadataShellOracle\nrootLogger.level=OFF\n")
        java = ["java", "-Xms16m", "-Xmx128m", "-XX:ActiveProcessorCount=2",
                "-Dlog4j2.configurationFile=" + str(logging), "-cp", str(home / "libs" / "*"),
                "org.apache.kafka.shell.MetadataShell", "--snapshot", str(snapshot)]
        for command in commands:
            oracle = subprocess.run([*java, *command], capture_output=True, text=True, timeout=30)
            assert oracle.returncode == 0, (command, oracle.stdout, oracle.stderr)
            assert " ERROR " not in oracle.stdout, oracle.stdout
            corpus["commands"].append({"command": command, "output": oracle.stdout})
            if args.binary:
                native = subprocess.run([str(args.binary.resolve()), "metadata-shell", "--snapshot", str(snapshot), *command],
                                        capture_output=True, text=True, timeout=10,
                                        env={**os.environ, "PATH": "", "JAVA_HOME": ""})
                assert native.returncode == 0, (command, native.stderr)
                assert native.stdout == oracle.stdout, (command, native.stdout, oracle.stdout)
            print("PASS", command, flush=True)
    if args.export_corpus:
        args.export_corpus.write_text(json.dumps(corpus, indent=2) + "\n")


if __name__ == "__main__":
    main()
