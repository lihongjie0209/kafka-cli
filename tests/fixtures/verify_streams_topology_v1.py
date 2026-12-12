#!/usr/bin/env python3
"""Actual Kafka 4.4 full Streams graph vs original tool and local DSL topology."""
import argparse
import json
from pathlib import Path
import re
import subprocess
import time
from native_broker_fixture import BrokerFixture


def graph(text):
    """Canonicalize Kafka's original/local human-readable full graph."""
    nodes, topology, global_store, current = {}, None, False, None
    for line in text.splitlines():
        match = re.match(r"\s*Sub-topology: (\S+)(.*)", line)
        if match:
            topology, global_store, current = match[1], "global store" in match[2], None
            continue
        match = re.match(r"\s*(Source|Processor|Sink): (\S+) \((topics|stores|topic): (.*)\)", line)
        if match:
            kind, name, field, value = match.groups()
            assert name not in nodes, (name, text)
            current = {"scope": ("GLOBAL-" + kind.upper()) if global_store else "SUBTOPOLOGY",
                       "topology": None if global_store else topology,
                       "node_type": kind.upper(), "source_topics": [], "sink_topic": None,
                       "stores": [], "successors": []}
            if field == "topics":
                current["source_topics"] = sorted(filter(None, value.strip("[]").split(", ")))
            elif field == "stores":
                current["stores"] = sorted(filter(None, value.strip("[]").split(", ")))
            else:
                current["sink_topic"] = None if value == "null" else value
            nodes[name] = current
        elif current is not None and line.strip().startswith("-->"):
            value = line.strip()[3:].strip()
            current["successors"] = [] if value == "none" else sorted(value.split(", "))
    assert nodes, text
    return nodes


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True)
    parser.add_argument("--kafka-home", required=True)
    parser.add_argument("--keep", action="store_true")
    args = parser.parse_args()
    plugin = "group.streams.topology.description.plugin.class=org.apache.kafka.server.streams.InMemoryTopologyDescriptionPlugin\n"
    with BrokerFixture(args.binary, args.kafka_home, args.keep, extra_properties=plugin) as f:
        group, source, sink, global_topic = "native-streams-v1", "v1-input", "v1-output", "v1-global"
        process, log = None, None
        classes, state_dir = f.root / "classes", f.root / "state"
        classes.mkdir()
        f.run("compile-workload", ["javac", "--release", "17", "-cp", str(f.home / "libs/*"),
                                   "-d", classes, Path(__file__).with_name("NativeStreamsWorkload.java")])

        def cli(label, *command, data=None):
            return f.cli(label, "-b", f.endpoint, "--timeout-ms", "5000", "--output", "json", *command, input=data)

        def query(label, *command):
            _, text = cli(label, *command)
            document = json.loads(text)
            assert not document.get("errors"), (label, document)
            return document["data"]

        def eventually(label, check):
            last = None
            for _ in range(120):
                if process is not None:
                    assert process.poll() is None, ("workload exited", log.name)
                try:
                    value = check()
                    if value:
                        return value
                except AssertionError as error:
                    last = str(error)
                time.sleep(.25)
            raise AssertionError((label, last, f.root))

        def start(label):
            nonlocal process, log
            log = (f.root / (label + ".log")).open("wb")
            command = f.java_args("NativeStreamsWorkload", f.endpoint, group, source, sink, state_dir, global_topic)
            index = command.index("-cp") + 1
            command[index] = str(classes) + ":" + command[index]
            process = subprocess.Popen(command, stdout=log, stderr=subprocess.STDOUT)
            eventually(label + " Stable", lambda: any(row["state"] == "Stable" and row["members"] == 1
                       for row in query(label + "-state", "streams-groups", "describe", "--group", group, "--state")))

        def stop():
            nonlocal process, log
            if process is not None:
                process.terminate()
                try:
                    process.wait(timeout=20)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()
                process = None
                log.close()
                log = None

        def native_graph(label):
            rows = query(label, "streams-groups", "describe", "--group", group, "--topology")
            assert rows, rows
            nodes = {}
            for row in rows:
                assert row["group"] == group and row["node"] not in nodes, row
                nodes[row["node"]] = {"scope": row["scope"],
                    "topology": row["topology"] if row["scope"] == "SUBTOPOLOGY" else None,
                    "node_type": row["node_type"],
                    "source_topics": sorted(filter(None, row["source_topics"].split(","))),
                    "sink_topic": row["sink_topic"], "stores": sorted(filter(None, row["stores"].split(","))),
                    "successors": sorted(filter(None, row["successors"].split(",")))}
            return nodes

        def committed(label):
            return next((row["current_offset"] for row in query(label, "streams-groups", "describe", "--group", group, "--offsets")
                         if row["topic"] == source), None)

        try:
            for topic in (source, sink, global_topic):
                query("create-" + topic, "topics", "create", "--topic", topic, "--partitions", "1")
            apis = query("actual-api-versions", "api-versions")
            version = next(row for row in apis if row["api_key"] == 89)
            assert version["max_version"] >= 1, version
            start("initial-app")
            cli("seed", "produce", "--topic", source, "--sync", data=b"red\nblue\nred\n")
            eventually("actual commit 3", lambda: committed("actual-commits") == 3)
            native = eventually("full graph stored", lambda: native_graph("actual-full-topology"))
            _, original = f.java("original-full-topology", "org.apache.kafka.tools.streams.StreamsGroupCommand",
                                  "--bootstrap-server", f.endpoint, "--describe", "--group", group, "--topology")
            oracle = graph(original)
            local = graph((f.root / "initial-app.log").read_text())
            # Local Topology#describe uses the logical repartition name; the
            # uploaded broker graph resolves the application's actual topic.
            actual_topics = {row["name"] for row in query("actual-topic-names", "topics", "list")}
            repartition = group + "-colors-repartition"
            assert repartition in actual_topics
            for node in local.values():
                node["source_topics"] = [repartition if name == "colors-repartition" else name
                                         for name in node["source_topics"]]
                if node["sink_topic"] == "colors-repartition":
                    node["sink_topic"] = repartition
            assert native == oracle == local, (native, oracle, local)
            assert {node["node_type"] for node in native.values()} == {"SOURCE", "PROCESSOR", "SINK"}
            assert len({node["topology"] for node in native.values() if node["scope"] == "SUBTOPOLOGY"}) == 2
            assert {node["scope"] for node in native.values()} == {"SUBTOPOLOGY", "GLOBAL-SOURCE", "GLOBAL-PROCESSOR"}
            assert any("color-counts" in node["stores"] for node in native.values())
            assert any("global-colors" in node["stores"] for node in native.values())
            assert sum(len(node["successors"]) for node in native.values()) >= 7
            print("PASS actual API89 v1 complete graph: all nodes/types/topics/stores/edges/global-store match original and local DSL", flush=True)
            stop()
            eventually("inactive graph still available", lambda: native_graph("inactive-full-topology") == native)
            start("restart-app")
            cli("append", "produce", "--topic", source, "--sync", data=b"red\n")
            eventually("restart commit 4", lambda: committed("restart-commits") == 4)
            assert native_graph("restart-full-topology") == native
            _, text = cli("actual-output", "consume", "--topic", sink, "--partition", "0", "--offset", "earliest",
                          "--timeout-ms", "1000", "--max-messages", "100", "--json")
            assert any(row.get("value") == "3" for row in map(json.loads, filter(None, text.splitlines()))), text
            (f.root / "graph-proof.json").write_text(json.dumps({"api89": version, "nodes": native,
                        "original_equal": True, "local_dsl_equal": True, "restart_equal": True}, indent=2))
            print("PASS topology retained inactive and across real app restart; resumed red count=3 and commit=4", flush=True)
        finally:
            stop()
            (f.root / "application-cleanup.json").write_text(json.dumps({"process_reaped": process is None}))


if __name__ == "__main__":
    main()
