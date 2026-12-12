#!/usr/bin/env python3
"""Differential and startup acceptance against unmodified Kafka 4.3.1 jars.

python3 tests/fixtures/verify_offline.py --kafka-home KAFKA_HOME --binary NATIVE
Add --startup for static/SCRAM and standalone/initial-voter broker acceptance.
All generated files and broker logs live in a temporary directory, preserved
only with --keep. The supplied binary must be built from this worktree.
"""
import argparse
import base64
import hashlib
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import tempfile
import time

FIXTURES = Path(__file__).resolve().parent
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--kafka-home", type=Path, required=True)
parser.add_argument("--binary", type=Path, required=True)
parser.add_argument("--startup", action="store_true")
parser.add_argument("--keep", action="store_true")
args = parser.parse_args()
binary = args.binary.resolve()
root = Path(tempfile.mkdtemp(prefix="kafka-offline-acceptance-"))
classpath = str(root) + os.pathsep + str(args.kafka_home.resolve() / "libs" / "*")

def run(command, ok=True, timeout=60):
    result = subprocess.run(list(map(str, command)), capture_output=True, text=True, timeout=timeout)
    if ok and result.returncode:
        raise AssertionError(f"command failed: {command}\n{result.stdout}\n{result.stderr}")
    if not ok and not result.returncode:
        raise AssertionError(f"command unexpectedly succeeded: {command}\n{result.stdout}")
    return result.stdout + result.stderr

def java(klass, *arguments):
    return ["java", "-cp", classpath, klass, *arguments]

def native(flag, path, ok=True):
    return run([binary, "dump-log", "--files", path, flag], ok=ok)

def native_json(output):
    return [json.loads(line.split(maxsplit=2)[2]) for line in output.splitlines() if line.startswith("offset:") and line.split(maxsplit=2)[2].startswith("{")]

def free_port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]

def startup(mode):
    broker_port, controller_port, client_port = free_port(), free_port(), free_port()
    data = root / (mode + "-data")
    template = "offline-static.properties" if mode == "static" else "offline-dynamic.properties"
    text = (FIXTURES / template).read_text().replace("@DATA_DIR@", str(data))
    for before, after in [("29892", broker_port), ("29893", controller_port), ("29894", client_port), ("29992", broker_port), ("29993", controller_port)]:
        text = text.replace(before, str(after))
    config = root / (mode + ".properties")
    config.write_text(text)
    command = [binary, "storage", "format", "--config", config, "--cluster-id", "MkU3OEVBNTcwNTJENDM2Qk", "--release-version", "4.0-IV3"]
    if mode == "standalone":
        command += ["--standalone"]
    elif mode == "initial":
        directory = base64.urlsafe_b64encode(bytes(range(16))).decode().rstrip("=")
        command += ["--initial-controllers", f"1@127.0.0.1:{controller_port}:{directory}"]
    else:
        command += ["--add-scram", "SCRAM-SHA-256=[name=oracle,password=oracle-secret]", "--add-scram", "SCRAM-SHA-512=[name=oracle,password=oracle-secret]"]
    run(command)
    reader = run(java("OfflineKafkaOracle", "read", data))
    assert "metadata.version" in reader and "featureLevel=25" in reader
    if mode == "static":
        assert "mechanism=1" in reader and "mechanism=2" in reader
    (root / (mode + "-reader.txt")).write_text(reader)
    with (root / (mode + "-broker.log")).open("w") as log:
        process = subprocess.Popen(java("kafka.Kafka", config), stdout=log, stderr=subprocess.STDOUT)
        try:
            deadline = time.monotonic() + 60
            while True:
                if process.poll() is not None:
                    raise AssertionError(f"{mode} broker exited: {(root / (mode + '-broker.log')).read_text()}")
                try:
                    with socket.create_connection(("127.0.0.1", broker_port), timeout=1):
                        break
                except OSError:
                    if time.monotonic() > deadline:
                        raise AssertionError(f"{mode} broker startup timeout")
                    time.sleep(0.2)
            base = java("org.apache.kafka.tools.TopicCommand", "--bootstrap-server", f"127.0.0.1:{client_port if mode == 'static' else broker_port}")
            auth256 = ["--command-config", FIXTURES / "offline-client-256.properties"] if mode == "static" else []
            auth512 = ["--command-config", FIXTURES / "offline-client-512.properties"] if mode == "static" else []
            topic = "native-bootstrap-proof"
            created = run(base + auth256 + ["--create", "--topic", topic, "--partitions", "1", "--replication-factor", "1"])
            described = run(base + auth512 + ["--describe", "--topic", topic])
            assert "Created topic" in created and "Leader: 1" in described and "Isr: 1" in described
            (root / (mode + "-proof.txt")).write_text(created + described)
        finally:
            process.terminate()
            try:
                process.wait(timeout=30)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()
    print(f"PASS official reader + broker startup + topic create/describe: {mode}")

try:
    print("binary sha256:", hashlib.sha256(binary.read_bytes()).hexdigest())
    run(["javac", "-proc:none", "-cp", classpath, "-d", root, FIXTURES / "OfflineKafkaOracle.java"])
    generated = root / "generated"
    run(java("OfflineKafkaOracle", "generate", generated))
    comparison = root / "00000000000000000000.log"
    for fixture in sorted(generated.glob("*.log")):
        group = fixture.stem.split("-")[0]
        flags = {"cluster": "--cluster-metadata-decoder", "control": "--cluster-metadata-decoder", "offsets": "--offsets-decoder", "transaction": "--transaction-log-decoder", "share": "--share-group-state-decoder", "remote": "--remote-log-metadata-decoder"}
        flag = flags[group]
        shutil.copyfile(fixture, comparison)
        output = native(flag, comparison)
        decoded = native_json(output)
        official = run(java("org.apache.kafka.tools.DumpLogSegments", "--files", comparison, flag))
        (root / (fixture.stem + "-official.txt")).write_text(official)
        (root / (fixture.stem + "-native.txt")).write_text(output)
        if group in ("offsets", "transaction", "share"):
            line = next(line for line in official.splitlines() if " payload: " in line)
            key, value = line.split(" key: ", 1)[1].split(" payload: ", 1)
            key, value = json.loads(key), None if value.strip() in ("NULL", "null", "<DELETE>") else json.loads(value)
            assert decoded[0]["key"]["data"] == key["data"], (fixture, decoded, key)
            assert (None if decoded[0]["value"] is None else decoded[0]["value"]["data"]) == (None if value is None else value["data"]), (fixture, decoded, value)
        elif group == "control":
            assert "endTxnMarker: COMMIT" in output and "coordinatorEpoch: 7" in output
            assert "COMMIT" in official and "coordinatorEpoch: 7" in official
        elif group == "cluster":
            assert decoded[0]["data"] == {"name": "metadata.version", "featureLevel": 25}
            assert "metadata.version" in official and "25" in official
            assert "SnapshotHeader" in output and "SnapshotFooter" in output
        else:
            assert decoded[0]["data"]["brokerId"] == 7 and decoded[0]["data"]["eventTimestampMs"] == 1234
            assert "brokerId=7" in official and "eventTimestampMs=1234" in official
        # Real official batch, truncated and CRC-corrupt variants must exit nonzero.
        original = fixture.read_bytes()
        comparison.write_bytes(original[:-1])
        native(flag, comparison, ok=False)
        damaged = bytearray(original)
        damaged[-1] ^= 1
        comparison.write_bytes(damaged)
        native(flag, comparison, ok=False)
        print("PASS official decoder differential + truncation/CRC:", fixture.name)
    snapshot = generated / "00000000000000000000.snapshot"
    native_snapshot = run([binary, "dump-log", "--files", snapshot])
    official_snapshot = run(java("org.apache.kafka.tools.DumpLogSegments", "--files", snapshot))
    assert "producerId: 99" in native_snapshot and "producerId: 99" in official_snapshot
    snapshot.write_bytes(b"\x00\x02" + snapshot.read_bytes()[2:])
    run([binary, "dump-log", "--files", snapshot], ok=False)
    print("PASS official producer snapshot v1 + unknown version rejection")
    if args.startup:
        for mode in ("static", "standalone", "initial"):
            startup(mode)
    print("PASS offline acceptance")
finally:
    if args.keep:
        print("evidence directory:", root)
    else:
        shutil.rmtree(root)
