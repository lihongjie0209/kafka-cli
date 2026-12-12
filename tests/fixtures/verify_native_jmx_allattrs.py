#!/usr/bin/env python3
"""Real metadata-driven attributes, standard open data, and independent Java batch oracle."""
import argparse
import hashlib
import json
from pathlib import Path
import selectors
import socket
import subprocess
import tempfile


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True)
    args = parser.parse_args()
    root = Path(tempfile.mkdtemp(prefix="kafka-native-jmx-allattrs-"))
    print("evidence directory:", root, flush=True)
    binary = str(Path(args.binary).resolve())
    server = None
    passed = False

    def run(label, command):
        result = subprocess.run(list(map(str, command)), capture_output=True, text=True, timeout=45)
        (root / (label + ".stdout")).write_text(result.stdout)
        (root / (label + ".stderr")).write_text(result.stderr)
        assert result.returncode == 0, (label, result.returncode, result.stdout, result.stderr)
        return result.stdout

    def line():
        with selectors.DefaultSelector() as selector:
            selector.register(server.stdout, selectors.EVENT_READ)
            assert selector.select(15), "server oracle timeout"
            return server.stdout.readline().decode().strip()

    def sessions():
        server.stdin.write(b"ids\n")
        server.stdin.flush()
        result = line()
        assert result == "IDS" or result.startswith("IDS "), result
        return set(result.split()[1:])

    def native(label, name):
        before = sessions()
        command = [binary, "--output", "json", "jmx", "--jmx-url", url, "--one-time"]
        if name:
            command += ["--object-name", name]
        document = json.loads(run(label, command))
        assert sessions().issubset(before), "native leaked connection"
        assert not document["errors"] and all(row["error"] is None for row in document["data"]), document
        return {(row["object_name"], row["attribute"]): row["value"] for row in document["data"]}

    try:
        run("compile", ["javac", "-J-Xmx128m", "-d", root, Path(__file__).with_name("NativeJmxFixture.java")])
        with socket.socket() as reserved:
            reserved.bind(("127.0.0.1", 0))
            port = reserved.getsockname()[1]
        with (root / "server.log").open("wb") as log:
            server = subprocess.Popen(["java", "-Xms32m", "-Xmx128m", "-XX:ActiveProcessorCount=2", "-cp", str(root),
                                       "NativeJmxFixture", "server", str(port), str(root / "object.ser")],
                                      stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=log)
            ready = line()
            assert ready.startswith("READY "), ready
            url = ready.removeprefix("READY ")
            (root / "binary-sha256.txt").write_text(hashlib.sha256(Path(binary).read_bytes()).hexdigest() + "\n")
            values = native("sample-all", "fixture:type=Sample")
            sample = {attribute: value for (name, attribute), value in values.items()}
            oracle = run("java-all", ["java", "-Xmx128m", "-XX:ActiveProcessorCount=2", "-cp", root,
                                      "NativeJmxFixture", "query-all", url, "fixture:type=Sample"])
            assert set(sample) == {item.split("=", 1)[0] for item in oracle.splitlines()}, (sample, oracle)
            assert "Unavailable" not in sample and sample["Value"] == 42
            assert sample["Composite"] == {"count": 42, "label": "real-composite"}, sample
            assert sample["Mapping"] == {"count": 42, "active": True}, sample
            assert sample["Names"] == ["alpha", "beta"] and sample["Values"] == [1, 2, 3], sample
            assert "RUNNABLE" in json.dumps(sample["State"]) and "java.lang.String" in json.dumps(sample["Kind"]), sample
            print("PASS metadata all attributes equals real Java batch names; throwing getter omitted; actual compound/map/list/enum/Class values", flush=True)
            memory = native("memory-all", "java.lang:type=Memory")
            heap = memory[("java.lang:type=Memory", "HeapMemoryUsage")]
            assert set(heap) == {"init", "used", "committed", "max"} and 0 <= heap["used"] <= heap["committed"] <= heap["max"], heap
            runtime = native("runtime-all", "java.lang:type=Runtime")
            properties = runtime[("java.lang:type=Runtime", "SystemProperties")]["java_tabular_rows"]
            assert any(row["key"] == "java.version" for row in properties), properties
            assert runtime[("java.lang:type=Runtime", "Uptime")] > 0
            print("PASS actual platform CompositeData/TabularData and numeric lifecycle state", flush=True)
            broad = native("all-beans-all-attributes", None)
            assert len(broad) > len(values) and ("fixture:type=Sample", "Value") in broad
            print("PASS all discovered real JVM beans/attributes with bounded data-only decoding and session cleanup", flush=True)
            passed = True
    finally:
        forced = False
        if server:
            server.stdin.close()
            try:
                server.wait(timeout=15)
            except subprocess.TimeoutExpired:
                forced = True
                server.kill()
                server.wait()
            server.stdout.close()
        (root / "cleanup.json").write_text(json.dumps({"passed": passed, "pid": server.pid if server else None,
                                                        "exit_code": server.returncode if server else None, "forced": forced}))
        assert server is None or (server.returncode == 0 and not forced)


if __name__ == "__main__":
    main()
