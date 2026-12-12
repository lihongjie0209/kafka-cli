#!/usr/bin/env python3
"""Real official Streams application, administered and observed by the Rust CLI."""
import argparse
import json
from pathlib import Path
import shutil
import signal
import subprocess
import time
from native_broker_fixture import BrokerFixture


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True)
    parser.add_argument("--kafka-home", required=True)
    parser.add_argument("--keep", action="store_true")
    parser.add_argument("--only-all-groups", action="store_true")
    args = parser.parse_args()
    with BrokerFixture(args.binary, args.kafka_home, keep=args.keep,
                       extra_properties="share.coordinator.state.topic.replication.factor=1\nshare.coordinator.state.topic.min.isr=1\n") as fixture:
        root = fixture.root
        application = None
        application_log = None
        classic = None
        group = "native-streams-recovery"
        input_topic, output_topic = "streams-input", "streams-output"
        state_dir = root / "streams-state"
        classes = root / "classes"
        classes.mkdir()
        source = Path(__file__).with_name("NativeStreamsWorkload.java")
        fixture.run("compile-workload", ["javac", "--release", "17", "-cp", str(fixture.home / "libs/*"), "-d", classes, source])

        def cli(label, *command, success=True, data=None):
            code, text = fixture.cli(label, "-b", fixture.endpoint, "--timeout-ms", "5000", "--output", "json", *command, success=False, input=data)
            if success:
                assert code == 0, (label, code, text)
            return code, text

        def query(label, *command):
            code, text = cli(label, *command)
            document = json.loads(text)
            assert not document.get("errors"), (label, document)
            return document["data"]

        def eventually(label, check):
            last = None
            for _ in range(120):
                if application is not None:
                    assert application.poll() is None, ("application stopped", application_log.name)
                try:
                    value = check()
                    if value:
                        return value
                except AssertionError as error:
                    last = str(error)
                time.sleep(.25)
            raise AssertionError((label, last, root))

        def start_app(label):
            nonlocal application, application_log
            application_log = (root / f"{label}.log").open("wb")
            command = fixture.java_args("NativeStreamsWorkload", fixture.endpoint, group, input_topic, output_topic, state_dir)
            cp = command.index("-cp") + 1
            command[cp] = str(classes) + ":" + command[cp]
            application = subprocess.Popen(command, stdout=application_log, stderr=subprocess.STDOUT)
            eventually(label + " stable", lambda: any(row["state"] == "Stable" and row["members"] == 1 for row in query(label + "-state", "streams-groups", "describe", "--group", group, "--state")))

        def stop_app():
            nonlocal application, application_log
            if application is not None:
                application.terminate()
                try:
                    application.wait(timeout=20)
                except subprocess.TimeoutExpired:
                    application.kill()
                    application.wait()
                application = None
                application_log.close()
                application_log = None

        def offsets(label):
            return query(label, "streams-groups", "describe", "--group", group, "--offsets")

        def topic_names(label):
            return {row if isinstance(row, str) else row.get("topic", row.get("name")) for row in query(label, "topics", "list")}

        def input_offset(label):
            rows = offsets(label)
            assigned = next((row for row in rows if row["topic"] == input_topic and row["partition"] == 0), None)
            if assigned is not None:
                return assigned
            # Like Java's Streams command, the inactive view contains no task
            # assignments. Read the retained commits via the Rust generic view.
            committed = query(label + "-retained", "groups", "describe", "--group", group)
            row = next((row for row in committed if row["topic"] == input_topic and row["partition"] == 0), None)
            if row is not None:
                return {"current_offset": row["committed_offset"], "log_end_offset": row["log_end_offset"], "lag": row["lag"]}
            high = query(label + "-end", "offsets", "--topic", input_topic, "--time", "latest")[0]["offset"]
            return {"current_offset": None, "log_end_offset": high, "lag": high}

        def output_values(label):
            _, text = cli(label, "consume", "--topic", output_topic, "--partition", "0", "--offset", "earliest", "--timeout-ms", "1000", "--max-messages", "1000", "--json")
            return [json.loads(line) for line in text.splitlines() if line.strip()]

        def check_all_groups():
            processes, logs = [], []
            expected = {group: "Streams", "all-groups-classic": "Classic",
                        "all-groups-consumer": "Consumer", "all-groups-share": "Share"}
            try:
                # Real active members of every type, not IDs inferred from names.
                for kind in ("classic", "consumer", "share"):
                    name = "all-groups-" + kind
                    log = (root / (name + ".log")).open("wb")
                    logs.append(log)
                    command = [fixture.binary, "-b", fixture.endpoint]
                    if kind == "share":
                        command += ["share-consume", "--topic", input_topic, "--group", name]
                    else:
                        props = root / (name + ".properties")
                        props.write_text("group.protocol=" + kind + "\n")
                        command += ["--command-config", props]
                        command += ["consume", "--topic", input_topic, "--group", name,
                                    "--from-beginning"]
                    processes.append(subprocess.Popen(command, stdout=log, stderr=subprocess.STDOUT))
                    action = "share-groups" if kind == "share" else "groups"
                    eventually(name + " actual member", lambda: bool(query(name + "-members", action, "describe", "--group", name, "--members")))
                all_rows = query("all-groups-live", "all-groups", "list")
                assert {row["group"]: row["group_type"] for row in all_rows} == expected, all_rows
                fixtures = [("all", [], set(expected)),
                            ("consumer", ["--consumer"], {"all-groups-classic", "all-groups-consumer"}),
                            ("share", ["--share"], {"all-groups-share"}),
                            ("streams", ["--streams"], {group})]
                for kind in ("classic", "consumer", "share", "streams"):
                    fixtures.append(("type-" + kind, ["--group-type", kind],
                                     {name for name, value in expected.items() if value.lower() == kind}))
                for protocol in sorted({row["protocol"] for row in all_rows} | {"unknown-protocol"}):
                    fixtures.append(("protocol-" + (protocol or "empty"), ["--protocol", protocol],
                                     {row["group"] for row in all_rows if row["protocol"] == protocol}))
                fixtures.append(("combined-mismatch", ["--group-type", "streams", "--protocol", "consumer"], set()))
                for label, options, names in fixtures:
                    rows = query("all-groups-" + label, "all-groups", "list", *options)
                    assert {row["group"] for row in rows} == names, (label, rows, names)
                    _, original = fixture.java("original-all-groups-" + label, "org.apache.kafka.tools.GroupsCommand",
                                               "--bootstrap-server", fixture.endpoint, "--list", *options)
                    original_names = {line.split()[0] for line in original.splitlines()
                                      if line.split() and line.split()[0] in expected}
                    assert original_names == names, (label, original, names)
                    assert all(process.poll() is None for process in processes)
                    print("PASS active all-groups native/Java", label, sorted(names), flush=True)
            finally:
                for process in processes:
                    if process.poll() is None:
                        process.send_signal(signal.SIGINT)
                        try:
                            process.wait(timeout=15)
                        except subprocess.TimeoutExpired:
                            process.kill()
                            process.wait()
                for log in logs:
                    log.close()
                (root / "all-groups-cleanup.json").write_text(json.dumps({"processes_reaped": all(p.poll() is not None for p in processes)}))

        try:
            for topic in (input_topic, output_topic):
                cli("create-" + topic, "topics", "create", "--topic", topic, "--partitions", "1")
            apis = query("actual-api-versions", "api-versions")
            print("ACTUAL_STREAMS_APIS", [(row["api_key"], row["min_version"], row["max_version"]) for row in apis if row["api_key"] in (88, 89)], flush=True)
            start_app("initial-app")
            cli("seed-input", "produce", "--topic", input_topic, "--sync", data=b"red\nblue\nred\n")
            eventually("input committed", lambda: input_offset("initial-offsets")["current_offset"] == 3)
            check_all_groups()
            if args.only_all_groups:
                return
            members = query("actual-members", "streams-groups", "describe", "--group", group, "--members")
            assert len(members) == 1 and members[0]["assignments"], members
            listed = query("actual-list", "streams-groups", "list", "--state")
            assert any(row["group"] == group for row in listed), listed
            fixture.java("original-state", "org.apache.kafka.tools.streams.StreamsGroupCommand", "--bootstrap-server", fixture.endpoint, "--describe", "--group", group, "--state")
            topology_code, topology_text = cli("actual-topology", "streams-groups", "describe", "--group", group, "--topology", success=False)
            assert topology_code != 0 and "v1" in topology_text, (topology_code, topology_text)
            assert next(row for row in apis if row["api_key"] == 89)["max_version"] == 0
            print("PASS actual API89 v0 group; full graph rejected explicitly as requiring v1, not invented from v0 tasks", flush=True)
            baseline = input_offset("before-active-rejections")
            java_code, java_text = fixture.java("original-active-delete-offsets", "org.apache.kafka.tools.streams.StreamsGroupCommand", "--bootstrap-server", fixture.endpoint, "--delete-offsets", "--group", group, "--input-topic", input_topic, success=False)
            assert "subscribed" in java_text.lower(), java_text
            rust_code, rust_text = cli("native-active-delete-offsets", "streams-groups", "delete-offsets", "--group", group, "--input-topic", input_topic, "--execute", success=False)
            failed = json.loads(rust_text)
            assert rust_code == java_code and failed["errors"] and all(row["status"] == "FAILED" and row["error"] for row in failed["data"]), (java_code, rust_code, failed)
            for action in (["reset-offsets", "--group", group, "--input-topic", input_topic, "--to-earliest", "--execute"], ["delete-offsets", "--group", group, "--input-topic", input_topic, "--execute"], ["delete", "--group", group, "--execute"]):
                _, text = cli("active-" + action[0], "streams-groups", *action, success=False)
                assert any(word in text.lower() for word in ("inactive", "nonempty", "not empty", "subscribed")), text
                assert input_offset("active-offsets-unchanged")["current_offset"] == baseline["current_offset"]
            first_output = output_values("initial-output")
            assert any(row["key"] == "red" and row["value"] == "2" for row in first_output), first_output
            internals = {group + "-color-counts-changelog", group + "-colors-repartition"}
            assert internals.issubset(topic_names("initial-real-internal-topics"))
            stop_app()
            eventually("inactive", lambda: all(row["state"] == "Empty" and row["members"] == 0 for row in query("inactive-state", "streams-groups", "describe", "--group", group, "--state")))
            assert offsets("inactive-assignment-view") == []
            _, inactive_java = fixture.java("original-inactive-offset-view", "org.apache.kafka.tools.streams.StreamsGroupCommand", "--bootstrap-server", fixture.endpoint, "--describe", "--group", group, "--offsets")
            assert input_topic not in inactive_java, inactive_java
            cli("stopped-input", "produce", "--topic", input_topic, "--sync", data=b"red\nblue\n")
            stopped = input_offset("stopped-lag")
            assert stopped["current_offset"] == 3 and stopped["log_end_offset"] == 5 and stopped["lag"] == 2, stopped
            # Lose only the application's local state; recover from its real
            # Kafka changelog at the previously committed input position.
            shutil.rmtree(state_dir)
            start_app("restored-app")
            eventually("restored offsets", lambda: input_offset("restored-offsets")["current_offset"] == 5 and input_offset("restored-lag")["lag"] == 0)
            restored_output = output_values("restored-output")
            assert any(row["key"] == "red" and row["value"] == "3" for row in restored_output), restored_output
            print("PASS real Streams group state/members/offsets, active admin refusal and changelog recovery with committed-offset/lag continuity", flush=True)
            stop_app()
            eventually("inactive after restore", lambda: all(row["state"] == "Empty" for row in query("inactive-restored-state", "streams-groups", "describe", "--group", group, "--state")))
            java_code, java_text = fixture.java("original-inactive-delete-offsets", "org.apache.kafka.tools.streams.StreamsGroupCommand", "--bootstrap-server", fixture.endpoint, "--delete-offsets", "--group", group, "--input-topic", input_topic, success=False)
            assert "Successful" in java_text and input_offset("java-deleted-input")["current_offset"] is None, java_text
            query("restore-identical-offset", "streams-groups", "reset-offsets", "--group", group, "--input-topic", input_topic, "--to-offset", "5", "--execute")
            code, text = cli("native-inactive-delete-offsets", "streams-groups", "delete-offsets", "--group", group, "--input-topic", input_topic, "--execute")
            assert code == java_code and not json.loads(text)["errors"]
            assert input_offset("native-deleted-input")["current_offset"] is None
            query("restore-before-reset", "streams-groups", "reset-offsets", "--group", group, "--input-topic", input_topic, "--to-offset", "5", "--execute")
            plan = query("reset-dry-run", "streams-groups", "reset-offsets", "--group", group, "--input-topic", input_topic, "--to-earliest", "--dry-run")
            assert all(row["new_offset"] == 0 for row in plan) and input_offset("dry-run-unchanged")["current_offset"] == 5
            query("reset-execute", "streams-groups", "reset-offsets", "--group", group, "--input-topic", input_topic, "--to-earliest", "--delete-all-internal-topics", "--execute")
            assert input_offset("after-reset")["current_offset"] == 0
            eventually("reset deleted real internal topics", lambda: not internals.intersection(topic_names("reset-internal-topics-absent")))
            shutil.rmtree(state_dir)
            start_app("reset-app")
            eventually("replayed offsets", lambda: input_offset("replayed-offsets")["current_offset"] == 5)
            replayed = output_values("replayed-output")
            assert internals.issubset(topic_names("recreated-internal-topics"))
            assert len(replayed) == 10 and [(row["key"], row["value"]) for row in replayed[-5:]] == [("red", "1"), ("blue", "1"), ("red", "2"), ("red", "3"), ("blue", "2")], replayed
            stop_app()
            eventually("inactive for delete", lambda: all(row["state"] == "Empty" for row in query("delete-ready-state", "streams-groups", "describe", "--group", group, "--state")))
            query("delete-streams-group", "streams-groups", "delete", "--group", group, "--delete-all-internal-topics", "--execute")
            assert not any(row["group"] == group for row in query("deleted-group-list", "streams-groups", "list"))
            eventually("delete removed real internal topics", lambda: not internals.intersection(topic_names("deleted-internal-topics-absent")))
            assert {input_topic, output_topic}.issubset(topic_names("user-topics-preserved"))
            print("PASS Java/Rust inactive offset deletion agree; dry-run/reset/internal topic deletion/replay/group delete complete", flush=True)

            # The shared FFI result path must also preserve classic group rows.
            classic_group = "native-classic-offset-delete"
            props = root / "classic.properties"
            props.write_text("session.timeout.ms=6000\nheartbeat.interval.ms=1000\nauto.commit.interval.ms=100\n")
            with (root / "classic-consumer.log").open("wb") as consumer_log:
                classic = subprocess.Popen([fixture.binary, "-b", fixture.endpoint, "--command-config", props, "consume", "--topic", input_topic, "--group", classic_group, "--from-beginning"], stdout=consumer_log, stderr=subprocess.STDOUT)
                def classic_offsets(label):
                    return query(label, "groups", "describe", "--group", classic_group)
                eventually("classic committed", lambda: any(row.get("committed_offset") == 5 for row in classic_offsets("classic-offsets")))
                java_code, java_text = fixture.java("classic-original-active-delete", "org.apache.kafka.tools.consumer.group.ConsumerGroupCommand", "--bootstrap-server", fixture.endpoint, "--delete-offsets", "--group", classic_group, "--topic", input_topic, success=False)
                code, text = cli("classic-native-active-delete", "groups", "delete-offsets", "--group", classic_group, "--topic", input_topic, "--execute", success=False)
                doc = json.loads(text)
                assert code == java_code and "subscribed" in java_text.lower() and doc["errors"] and all(row["status"] == "FAILED" for row in doc["data"]), (java_code, java_text, code, doc)
                classic.send_signal(signal.SIGINT)
                classic.wait(timeout=15)
                classic = None
                eventually("classic inactive", lambda: all(row["state"] == "Empty" for row in query("classic-empty", "groups", "describe", "--group", classic_group, "--state")))
                java_code, java_text = fixture.java("classic-original-inactive-delete", "org.apache.kafka.tools.consumer.group.ConsumerGroupCommand", "--bootstrap-server", fixture.endpoint, "--delete-offsets", "--group", classic_group, "--topic", input_topic, success=False)
                query("classic-restore-offset", "groups", "reset-offsets", "--group", classic_group, "--topic", input_topic, "--to-offset", "5", "--execute")
                code, text = cli("classic-native-inactive-delete", "groups", "delete-offsets", "--group", classic_group, "--topic", input_topic, "--execute")
                assert code == java_code and not json.loads(text)["errors"]
            print("PASS shared classic/streams per-partition offset outcomes match Java 4.3 active/inactive results and process exits", flush=True)
        finally:
            if classic is not None and classic.poll() is None:
                classic.kill()
                classic.wait()
            stop_app()


if __name__ == "__main__":
    main()
