#!/usr/bin/env python3
"""Official default-quota naming defect and native addressable read-only paths.

Native extension expectations are source-derived and explicitly separate from
official output parity. Official Java is the record writer and naming probe.
"""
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
    parser.add_argument("--kafka-home", type=Path, required=True)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--export-corpus", type=Path)
    parser.add_argument("--keep", action="store_true")
    args = parser.parse_args()
    root = Path(tempfile.mkdtemp(prefix="metadata-shell-default-quota-"))
    classpath = str(root) + os.pathsep + str(args.kafka_home.resolve() / "libs" / "*")
    source = Path(__file__).with_name("MetadataShellDefaultQuotaOracle.java")
    expected = json.loads(Path(__file__).with_name("metadata_shell_default_quota_native_extension.json").read_text())
    passed = False

    def run(label, command, env=None):
        result = subprocess.run(list(map(str, command)), capture_output=True, text=True, timeout=30, env=env)
        (root / (label + ".log")).write_text(result.stdout + result.stderr)
        assert result.returncode == 0, (label, result.returncode, result.stdout, result.stderr)
        return result

    try:
        run("compile", ["javac", "-J-Xmx128m", "-J-XX:ActiveProcessorCount=2", "-proc:none", "-cp", classpath, "-d", root, source])
        snapshot = root / "default-quotas.checkpoint"
        java = ["java", "-Xms16m", "-Xmx128m", "-XX:ActiveProcessorCount=2", "-cp", classpath]
        probe = run("official-node", [*java, "MetadataShellDefaultQuotaOracle", snapshot])
        assert probe.stdout == expected["official_node_probe"]
        logging = root / "log4j2.properties"
        logging.write_text("status=OFF\nname=QuotaOracle\nrootLogger.level=OFF\n")
        official = run("official-cli", [*java, "-Dlog4j2.configurationFile=" + str(logging),
                         "org.apache.kafka.shell.MetadataShell", "--snapshot", snapshot, "tree", "/image/clientQuotas"])
        values = {line.strip() for line in official.stdout.splitlines()}
        assert not {"100.0", "300.0", "400.0"} & values, official.stdout
        assert {"200.0", "1000.0"} <= values, official.stdout
        original = snapshot.read_bytes()
        environment = {**os.environ, "PATH": "", "JAVA_HOME": "", "PYTHONHOME": ""}
        for index, case in enumerate(expected["commands"]):
            # Logs are fixture output, so compare the native-created file set
            # before writing each log rather than counting fixture logs as writes.
            before = {p.name for p in root.iterdir()}
            native = subprocess.run([str(args.binary.resolve()), "metadata-shell", "--snapshot", str(snapshot), *case["command"]],
                                    capture_output=True, text=True, timeout=10, env=environment)
            assert {p.name for p in root.iterdir()} == before, "native reader created a file"
            assert snapshot.read_bytes() == original, "native reader modified snapshot bytes"
            (root / ("native-" + str(index) + ".log")).write_text(native.stdout + native.stderr)
            assert native.returncode == 0 and native.stdout == case["output"], (case, native.stdout, native.stderr)
        if args.export_corpus:
            expected.update({"snapshot_base64": base64.b64encode(original).decode(),
                             "snapshot_sha256": hashlib.sha256(original).hexdigest(),
                             "official_node_probe": probe.stdout,
                             "official_cli_probe": {"status": official.returncode, "stdout": official.stdout, "stderr": official.stderr}})
            args.export_corpus.write_text(json.dumps(expected, indent=2) + "\n")
        passed = True
        print("PASS five distinct quota entities; actual Java naming defect; native read-only paths")
    finally:
        if args.keep or not passed:
            print("evidence directory:", root)
        else:
            shutil.rmtree(root)


if __name__ == "__main__":
    main()
