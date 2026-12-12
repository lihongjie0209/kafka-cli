#!/usr/bin/env python3
"""Real queryNames/getAttributes with Kafka 4.4 JmxTool differential."""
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
    parser.add_argument("--baseline-binary")
    parser.add_argument("--kafka-home", required=True)
    parser.add_argument("--keep", action="store_true")
    args = parser.parse_args()
    root = Path(tempfile.mkdtemp(prefix="kafka-native-jmx-discovery-"))
    print("evidence directory:", root, flush=True)
    binary = str(Path(args.binary).resolve())
    server = None
    server_log = None
    passed = False
    session_evidence = []

    def run(label, command, success=True):
        result = subprocess.run(list(map(str, command)), capture_output=True, text=True, timeout=45)
        (root / (label + ".stdout")).write_text(result.stdout)
        (root / (label + ".stderr")).write_text(result.stderr)
        if success:
            assert result.returncode == 0, (label, result.returncode, result.stdout, result.stderr)
        return result

    def sessions():
        server.stdin.write(b"ids\n")
        server.stdin.flush()
        with selectors.DefaultSelector() as selector:
            selector.register(server.stdout, selectors.EVENT_READ)
            assert selector.select(5), "session identity oracle timeout"
            line = server.stdout.readline().decode().strip()
        assert line == "IDS" or line.startswith("IDS "), line
        return set(line.split()[1:])

    def native(label, names, attributes, selected_binary=None, success=True):
        command = [selected_binary or binary, "--output", "json", "jmx", "--jmx-url", url,
                   "--attributes", attributes, "--one-time"]
        for name in names:
            command += ["--object-name", name]
        before = sessions()
        result = run(label, command, False)
        after = sessions()
        session_evidence.append({"label": label, "before": sorted(before), "after": sorted(after)})
        assert after.issubset(before), (label, "native session survived", before, after)
        if success:
            assert result.returncode == 0, (label, result.returncode, result.stdout, result.stderr)
        return result

    def original(label, names, attributes, success=True):
        command = ["java", "-Xmx128m", "-XX:ActiveProcessorCount=2", "-cp", str(Path(args.kafka_home) / "libs" / "*"),
                   "org.apache.kafka.tools.JmxTool", "--jmx-url", url, "--attributes", attributes,
                   "--one-time", "true", "--report-format", "properties"]
        for name in names:
            command += ["--object-name", name]
        return run(label, command, success)

    def java(label, action, *options):
        return run(label, ["java", "-Xmx128m", "-XX:ActiveProcessorCount=2", "-cp", root, "NativeJmxFixture", action, url, *options])

    def canonical(name):
        domain, properties = name.split(":", 1)
        return domain + ":" + ",".join(sorted(properties.split(",")))

    def data(result):
        document = json.loads(result.stdout)
        assert not document["errors"] and all(row["error"] is None for row in document["data"]), document
        return {(canonical(row["object_name"]), row["attribute"]): row["value"] for row in document["data"]}

    def original_data(result):
        values = {}
        for line in result.stdout.splitlines():
            if line.startswith("fixture:"):
                # ObjectName properties themselves contain '=': split only
                # after the final attribute separator.
                bean, attribute_value = line.rsplit(":", 1)
                attribute, value = attribute_value.split("=", 1)
                values[(canonical(bean), attribute)] = int(value) if attribute == "Value" else value
        return values

    try:
        run("compile", ["javac", "-J-Xmx128m", "-J-XX:ActiveProcessorCount=2", "-d", root, Path(__file__).with_name("NativeJmxFixture.java")])
        with socket.socket() as reserved:
            reserved.bind(("127.0.0.1", 0))
            port = reserved.getsockname()[1]
        server_log = (root / "server.log").open("wb")
        server = subprocess.Popen(["java", "-Xms32m", "-Xmx128m", "-XX:ActiveProcessorCount=2", "-cp", str(root),
                                   "NativeJmxFixture", "server", str(port), str(root / "object.ser")],
                                  stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=server_log)
        with selectors.DefaultSelector() as selector:
            selector.register(server.stdout, selectors.EVENT_READ)
            assert selector.select(15), "JMX discovery server readiness timeout"
            line = server.stdout.readline().decode().strip()
        assert line.startswith("READY "), (line, server.poll())
        url = line.removeprefix("READY ")
        (root / "binary-sha256.txt").write_text(hashlib.sha256(Path(binary).read_bytes()).hexdigest() + "\n")
        if args.baseline_binary:
            baseline = native("baseline-no-discovery", ["fixture:type=Sample,*"], "Value", args.baseline_binary, False)
            assert baseline.returncode != 0 and "wildcard discovery is not implemented" in baseline.stderr
            baseline = native("baseline-getAttribute-missing", ["fixture:type=Sample"], "Missing", args.baseline_binary, False)
            assert baseline.returncode != 0 and "AttributeNotFoundException" in baseline.stdout

        selected = ["fixture:type=Sample,*"]
        actual = data(native("wildcard", selected, "Value,Name"))
        official = original_data(original("official-wildcard", selected, "Value,Name"))
        assert actual == official and len(actual) == 4, (actual, official)
        queried = java("queryNames-oracle", "query-names", selected[0]).stdout.splitlines()
        assert {name for name, _ in actual} == set(queried) and len(queried) == 2, (queried, actual)
        duplicate = data(native("overlapping-patterns", [*selected, "fixture:name=second,type=Sample"], "Value,Name"))
        assert duplicate == actual
        question = data(native("question-wildcard", ["fixture:type=Sample,name=sec?nd"], "Value"))
        assert question == {("fixture:name=second,type=Sample", "Value"): 42}, question
        print("PASS actual wildcard/?/overlap selection, independent queryNames and official JmxTool values", flush=True)

        broad = data(native("discover-all", [], "Value"))
        expected = {("fixture:type=Sample", "Value"): 42, ("fixture:name=second,type=Sample", "Value"): 42,
                    ("fixture:type=Other", "Value"): -7}
        assert broad == expected, broad
        # The original renderer treats its null query as non-pattern and
        # suppresses output if unrelated beans lack Value. Explicit *:* is the
        # equivalent server selection with its pattern-aware renderer enabled.
        suppressed = original("official-discover-all-renderer-gate", [], "Value")
        assert original_data(suppressed) == {} and suppressed.returncode == 0
        assert original_data(original("official-explicit-all-pattern", ["*:*"], "Value")) == expected
        all_names = set(java("all-queryNames-oracle", "query-names", "null").stdout.splitlines())
        assert {name for name, _ in broad}.issubset(all_names)
        print("PASS absent object-name actual discovery; original null-query renderer suppression recorded separately", flush=True)

        for attribute in ["Missing", "Unavailable"]:
            result = native("native-omitted-" + attribute, ["fixture:type=Sample"], attribute)
            assert data(result) == {}
            official = original("official-omitted-" + attribute, ["fixture:type=Sample"], attribute)
            assert original_data(official) == {} and official.returncode == 0
        mixed = data(native("mixed-batch", ["fixture:type=Sample"], "Value,Unavailable,Missing"))
        assert mixed == {("fixture:type=Sample", "Value"): 42}
        assert java("public-batch-oracle", "query-batch", "fixture:type=Sample", "Value,Unavailable,Missing").stdout.splitlines() == ["Value=42"]
        print("PASS real failing/absent getter omission and exit zero match official batch semantics; mixed subset is actual data", flush=True)

        missing = native("no-match", ["fixture:type=Missing*"], "Value", success=False)
        official = original("official-no-match", ["fixture:type=Missing*"], "Value", success=False)
        assert missing.returncode != 0 and official.returncode != 0 and "No matched" in missing.stdout + missing.stderr
        # Official JmxTool exits without explicitly closing its connector. Use
        # connection identities, so its short-lived surviving sessions cannot
        # mask a native leak or produce a false total-count failure.
        before = sessions()
        oracle = java("sessions-closed", "query").stdout.splitlines()
        assert oracle[:2] == ["42", "native-jmx-fixture"] and 1 <= int(oracle[2]) <= len(before) + 1, oracle
        assert sessions().issubset(before)
        print("PASS no-match refusal and per-native-call connection identity cleanup", flush=True)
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
            server_log.close()
        (root / "cleanup.json").write_text(json.dumps({"passed": passed, "pid": server.pid if server else None,
                                                        "exit_code": server.returncode if server else None, "forced": forced}))
        (root / "native-session-evidence.json").write_text(json.dumps(session_evidence))
        assert server is None or (server.returncode == 0 and not forced)
        if passed and not args.keep:
            shutil.rmtree(root)


if __name__ == "__main__":
    main()
