#!/usr/bin/env python3
"""Real native JRMP attribute reads, auth rejection and JMX session cleanup."""
import argparse
import hashlib
import json
from pathlib import Path
import selectors
import shutil
import socket
import subprocess
import tempfile


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True)
    parser.add_argument("--keep", action="store_true")
    args = parser.parse_args()
    root = Path(tempfile.mkdtemp(prefix="kafka-native-jmx-"))
    print("evidence directory:", root, flush=True)
    binary = str(Path(args.binary).resolve())
    processes = []
    passed = False

    def run(label, command, success=True):
        result = subprocess.run(list(map(str, command)), capture_output=True, text=True, timeout=45)
        (root / (label + ".stdout")).write_text(result.stdout)
        (root / (label + ".stderr")).write_text(result.stderr)
        assert "jmx-fixture-secret" not in result.stdout + result.stderr, "credential leak"
        if success:
            assert result.returncode == 0, (label, result.returncode, result.stdout, result.stderr)
        return result

    def native(label, url, attributes, auth=None, name="fixture:type=Sample", success=True):
        command = [binary, "--output", "json", "jmx", "--jmx-url", url, "--object-name", name,
                   "--attributes", attributes, "--one-time", "--request-timeout-ms", "5000"]
        if auth is not None:
            command += ["--jmx-auth-prop", auth]
        return run(label, command, success)

    def oracle(label, url, auth):
        result = run(label, ["java", "-Xmx128m", "-XX:ActiveProcessorCount=2", "-cp", root,
                             "NativeJmxFixture", "query", url, *(["auth"] if auth else [])])
        assert result.stdout.splitlines() == ["42", "native-jmx-fixture", "1"], result.stdout

    def start(auth):
        with socket.socket() as reserved:
            reserved.bind(("127.0.0.1", 0))
            port = reserved.getsockname()[1]
        label = "auth" if auth else "plain"
        log = (root / (label + "-server.log")).open("wb")
        process = subprocess.Popen(["java", "-Xms32m", "-Xmx128m", "-XX:ActiveProcessorCount=2", "-cp", str(root),
                                    "NativeJmxFixture", "server", str(port), str(root / (label + "-object-name.ser")),
                                    *(["auth"] if auth else [])], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=log)
        processes.append((process, log))
        with selectors.DefaultSelector() as selector:
            selector.register(process.stdout, selectors.EVENT_READ)
            assert selector.select(15), "JMX server readiness timeout"
            line = process.stdout.readline().decode().strip()
        assert line.startswith("READY "), (line, process.poll())
        return line.removeprefix("READY ")

    try:
        source = Path(__file__).with_name("NativeJmxFixture.java")
        run("compile", ["javac", "-J-Xmx128m", "-J-XX:ActiveProcessorCount=2", "-d", root, source])
        (root / "binary-sha256.txt").write_text(hashlib.sha256(Path(binary).read_bytes()).hexdigest() + "\n")
        for auth in [False, True]:
            label = "auth" if auth else "plain"
            url = start(auth)
            credentials = "fixture=jmx-fixture-secret" if auth else None
            result = native(label + "-read", url, "Value,Name,Values,Enabled", credentials)
            document = json.loads(result.stdout)
            assert not document["errors"], document
            assert all(row["error"] is None for row in document["data"]), document
            assert {row["attribute"]: row["value"] for row in document["data"]} == {
                "Value": 42, "Name": "native-jmx-fixture", "Values": [1, 2, 3], "Enabled": True}, document
            oracle(label + "-oracle", url, auth)
            for suffix, name, attribute in [
                ("missing-attribute", "fixture:type=Sample", "Missing"),
                ("missing-object", "fixture:type=Missing", "Value")]:
                result = native(label + "-" + suffix, url, attribute, credentials, name, success=False)
                document = json.loads(result.stdout)
                if suffix == "missing-attribute":
                    # Standard getAttributes omits failed/absent attributes.
                    assert result.returncode == 0 and not document["errors"] and document["data"] == [], document
                else:
                    assert result.returncode != 0 and document["errors"] and "No matched objects" in document["errors"][0], document
                # Only the oracle's own connection may remain active. Native
                # empty/error results must still close the newly-created JMX session.
                oracle(label + "-" + suffix + "-closed", url, auth)
            if auth:
                result = native("bad-credentials", url, "Value", "fixture=wrong", success=False)
                assert result.returncode != 0 and "authentication or authorization failed" in result.stderr, result.stderr
                oracle("bad-credentials-no-session", url, auth)
            print("PASS", label, "native long/string/int-array/boolean, batch omission/missing object and closed sessions", flush=True)
        passed = True
    finally:
        cleanup = []
        for process, log in processes:
            if process.stdin:
                process.stdin.close()
            forced = False
            try:
                process.wait(timeout=15)
            except subprocess.TimeoutExpired:
                forced = True
                process.kill()
                process.wait()
            cleanup.append({"pid": process.pid, "exit_code": process.returncode, "forced": forced})
            if process.stdout:
                process.stdout.close()
            log.close()
        (root / "cleanup.json").write_text(json.dumps({"passed": passed, "servers": cleanup}))
        assert all(item["exit_code"] == 0 and not item["forced"] for item in cleanup), cleanup
        if passed and not args.keep:
            shutil.rmtree(root)


if __name__ == "__main__":
    main()
