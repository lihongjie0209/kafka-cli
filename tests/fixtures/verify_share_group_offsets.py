#!/usr/bin/env python3
"""Real Share acknowledgements, offset mutations and original-tool differential."""
import argparse
import csv
import datetime
import json
import signal
import subprocess
import time
from native_broker_fixture import BrokerFixture


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True)
    parser.add_argument("--kafka-home", required=True)
    parser.add_argument("--keep", action="store_true")
    parser.add_argument("--only-boundaries", action="store_true",
                        help="skip previously verified successful strategy pairs")
    parser.add_argument("--extended", action="store_true",
                        help="Kafka 4.4 existing exact/current/CSV/export and CSV initialization targets")
    args = parser.parse_args()
    extra = "share.coordinator.state.topic.replication.factor=1\nshare.coordinator.state.topic.min.isr=1\n"
    with BrokerFixture(args.binary, args.kafka_home, args.keep, extra_properties=extra) as f:
        topic, group = "share-offset-records", "native-share-offsets"
        consumer, consumer_log = None, None

        def cli(label, *command, data=None, success=True):
            return f.cli(label, "-b", f.endpoint, "--timeout-ms", "5000", "--output", "json",
                         *command, input=data, success=success)

        def query(label, *command):
            _, text = cli(label, *command)
            doc = json.loads(text)
            assert not doc.get("errors"), (label, doc)
            assert all(not row.get("error") for row in doc["data"] if isinstance(row, dict)), (label, doc)
            return doc["data"]

        def eventually(label, check):
            last = None
            for _ in range(100):
                try:
                    result = check()
                    if result:
                        return result
                except AssertionError as error:
                    last = str(error)
                time.sleep(.2)
            raise AssertionError((label, last, f.root))

        def offsets(label):
            return {(row["topic"], row["partition"]): row["start_offset"]
                    for row in query(label, "share-groups", "describe", "--group", group, "--offsets")}

        def state(label):
            return query(label, "share-groups", "describe", "--group", group, "--state")

        def topics(label):
            return {row["name"] for row in query(label, "topics", "list")}

        def reset(label, strategy, java=False, dry=False, success=True, selection=None):
            selection = ["--topic", topic] if selection is None else selection
            flags = ["--group", group, *selection, *strategy, "--dry-run" if dry else "--execute"]
            if java:
                return f.java(label, "org.apache.kafka.tools.consumer.group.ShareGroupCommand",
                              "--bootstrap-server", f.endpoint, "--reset-offsets", *flags, success=success)
            return cli(label, "share-groups", "reset-offsets", *flags, success=success)

        def seed(label):
            target = datetime.datetime.fromtimestamp(stamps[5] / 1000, datetime.timezone.utc).isoformat(timespec="milliseconds")
            reset(label, ["--to-datetime", target])
            assert offsets(label + "-actual") == {(topic, 0): 5}

        def stop_consumer():
            nonlocal consumer, consumer_log
            if consumer is not None:
                if consumer.poll() is None:
                    consumer.send_signal(signal.SIGINT)
                    try:
                        consumer.wait(timeout=15)
                    except subprocess.TimeoutExpired:
                        consumer.kill()
                        consumer.wait()
                consumer = None
                consumer_log.close()
                consumer_log = None

        try:
            _, help_text = f.java("original-help", "org.apache.kafka.tools.consumer.group.ShareGroupCommand", "--help", success=False)
            assert all(option in help_text for option in ("--to-earliest", "--to-latest", "--to-datetime", "--all-topics"))
            if args.extended:
                assert all(option in help_text for option in ("--to-offset", "--to-current", "--from-file", "--export"))
            query("create-input", "topics", "create", "--topic", topic, "--partitions", "1")
            stamps = [int(time.time() * 1000) - 3_600_000 + i * 60_000 for i in range(8)]
            for index, timestamp in enumerate(stamps):
                cli(f"timestamp-{index}", "verifiable-producer", "--topic", topic,
                    "--max-messages", "1", "--message-create-time", str(timestamp), "--value-prefix", str(index))
            trim = f.root / "trim.json"
            trim.write_text(json.dumps({"partitions": [{"topic": topic, "partition": 0, "offset": 2}]}))
            query("trim", "delete-records", "--offset-json-file", str(trim), "--execute")
            assert query("actual-low", "offsets", "--topic", topic, "--time", "earliest")[0]["offset"] == 2
            cli("earliest-consumer-config", "configs", "alter", "--group", group,
                "--add-config", "share.auto.offset.reset=earliest", "--execute")
            # A fresh single broker creates/loads coordinator topics lazily.
            # As in the existing Share fixture, warm that service before the
            # measured consumer; never interpret a failed start as an ack.
            for attempt in range(20):
                code, text = cli(f"coordinator-warmup-{attempt}", "verifiable-share-consumer",
                                 "--topic", topic, "--group-id", "share-offset-warmup",
                                 "--max-messages", "0", success=False)
                if code == 0:
                    break
                time.sleep(.5)
            else:
                raise AssertionError(("Share coordinator warmup", text))
            consumer_log = (f.root / "real-share-consumer.log").open("wb")
            consumer = subprocess.Popen([f.binary, "-b", f.endpoint, "share-consume", "--topic", topic,
                                         "--group", group], stdout=consumer_log, stderr=subprocess.STDOUT)
            def acknowledged():
                assert consumer.poll() is None, ("consumer stopped", (f.root / "real-share-consumer.log").read_text())
                rows = query("actual-consumed-offsets", "share-groups", "describe", "--group", group, "--offsets")
                delivered = (f.root / "real-share-consumer.log").read_text()
                # Share start_offset is an in-flight lower bound, not a classic
                # committed-next-offset. Actual delivery plus lag=0 proves acks.
                return len(rows) == 1 and rows[0]["lag"] == 0 and all(f"{i}.0" in delivered for i in range(2, 8))
            eventually("real share acknowledged all records", acknowledged)
            assert consumer.poll() is None
            assert all(f"{i}.0" in (f.root / "real-share-consumer.log").read_text() for i in range(2, 8))
            before, before_topics = offsets("active-before"), topics("active-topics")
            for java in (False, True):
                for dry in (True, False):
                    label = f"active-reset-{java}-{dry}"
                    code, text = reset(label, ["--to-earliest"], java=java, dry=dry, success=False)
                    assert code != 0 and ("not empty" in text.lower() or "notempty" in text.lower()), (label, code, text)
                    assert offsets(label + "-unchanged") == before and topics(label + "-topics") == before_topics
                label = f"active-delete-{java}"
                if java:
                    _, text = f.java(label, "org.apache.kafka.tools.consumer.group.ShareGroupCommand",
                                     "--bootstrap-server", f.endpoint, "--delete-offsets", "--group", group,
                                     "--topic", topic, success=False)
                else:
                    _, text = cli(label, "share-groups", "delete-offsets", "--group", group, "--topic", topic, "--execute", success=False)
                assert any(word in text.lower() for word in ("not empty", "notempty", "subscribed")), (label, text)
                assert offsets(label + "-unchanged") == before and topics(label + "-topics") == before_topics
            print("PASS real Share consumption/acks and active native/Java reset/delete refusal", flush=True)
            stop_consumer()
            eventually("inactive share", lambda: all(row["state"] == "Empty" for row in state("inactive-state")))
            _, no_redelivery = cli("acked-records-not-redelivered", "share-consume", "--topic", topic,
                                   "--group", group, "--timeout-ms", "1000")
            assert not any(f"{i}.0" in no_redelivery for i in range(2, 8)), no_redelivery
            eventually("after ack probe inactive", lambda: all(row["state"] == "Empty" for row in state("ack-probe-empty")))

            date = datetime.datetime.fromtimestamp(stamps[4] / 1000, datetime.timezone.utc).isoformat(timespec="milliseconds")
            cases = [("earliest", ["--to-earliest"], 2, None), ("latest", ["--to-latest"], 8, None),
                     ("datetime", ["--to-datetime", date], 4, None),
                     ("all-topics", ["--to-earliest"], 2, ["--all-topics"])]
            if args.extended:
                plan, high_plan = f.root / "valid.csv", f.root / "high.csv"
                plan.write_text(f"{topic},0,4\n")
                high_plan.write_text(f"{topic},0,999\n")
                cases = [("exact", ["--to-offset", "4"], 4, None),
                         ("low-clamp", ["--to-offset", "0"], 2, None),
                         ("high-clamp", ["--to-offset", "999"], 8, None),
                         ("current", ["--to-current"], 5, None),
                         ("csv", ["--from-file", str(plan)], 4, []),
                         ("csv-high", ["--from-file", str(high_plan)], 8, [])]
            for name, strategy, expected, selection in ([] if args.only_boundaries else cases):
                for java in (False, True):
                    label = f"{name}-{java}"
                    seed(label + "-seed")
                    before, before_topics = offsets(label + "-before"), topics(label + "-before-topics")
                    reset(label + "-preview", strategy, java=java, dry=True, selection=selection)
                    assert offsets(label + "-preview-actual") == before and topics(label + "-preview-topics") == before_topics
                    reset(label + "-execute", strategy, java=java, selection=selection)
                    assert offsets(label + "-actual") == {(topic, 0): expected}
                    assert topics(label + "-preserved-topics") == before_topics
                print("PASS Share native/Java strategy", name, "dry-run unchanged and actual offset", expected, flush=True)

            if args.extended:
                seed("export-seed")
                before, before_topics = offsets("export-before"), topics("export-topics")
                for java in (False, True):
                    label = "export-" + str(java)
                    _, exported = reset(label, ["--to-current", "--export"], java=java, dry=True)
                    rows = []
                    for row in csv.reader(exported.splitlines()):
                        if len(row) in (3, 4) and row[-3] == topic:
                            rows.append(row)
                    assert len(rows) == 1 and rows[0][-2:] == ["0", "5"], (label, exported)
                    path = f.root / (label + ".csv")
                    with path.open("w", newline="") as output:
                        csv.writer(output).writerows(rows)
                    assert offsets(label + "-unchanged") == before and topics(label + "-topics") == before_topics
                    # Cross-read each implementation's own export with the other.
                    reset(label + "-roundtrip", ["--from-file", str(path)], java=not java, selection=[])
                    assert offsets(label + "-actual") == before
                print("PASS Share native/Java export is read-only and cross-import roundtrip preserves exact offset", flush=True)

            invalid = [("bad-datetime", ["--to-datetime", "not-a-date"], None),
                       ("bad-partition", ["--to-earliest"], ["--topic", topic + ":99"]),
                       ("bad-partition-number", ["--to-earliest"], ["--topic", topic + ":not-a-number"])]
            if args.extended:
                invalid = []
                for name, contents in [("bad-columns", f"{topic},0\n"),
                                       ("bad-number", f"{topic},0,nope\n")]:
                    path = f.root / (name + ".csv")
                    path.write_text(contents)
                    invalid.append((name, ["--from-file", str(path)], []))
            for name, strategy, selection in invalid:
                for java in (False, True):
                    label = f"invalid-{name}-{java}"
                    seed(label + "-seed")
                    before, before_topics = offsets(label + "-before"), topics(label + "-topics")
                    code, text = reset(label, strategy, java=java, success=False, selection=selection)
                    if java and name == "bad-columns":
                        # Original CSV mapper defaults the omitted offset to 0,
                        # then clamps to earliest. Native's existing strict row
                        # validation deliberately refuses without mutations.
                        assert code == 0 and offsets(label + "-actual") == {(topic, 0): 2}, (label, text)
                        assert topics(label + "-unchanged-topics") == before_topics
                        continue
                    if java:
                        # Original catches several execution exceptions, prints
                        # Error and returns exit 0. Preserve that differential.
                        assert any(word in text.lower() for word in ("error", "invalid")), (label, code, text)
                    else:
                        assert code != 0, (label, text)
                    assert offsets(label + "-unchanged") == before and topics(label + "-unchanged-topics") == before_topics
                if name == "bad-columns":
                    print("PASS Share CSV safety differential: native missing-offset refusal; Java defaults/clamps to earliest", flush=True)
                else:
                    print("PASS Share invalid plan native/Java zero offset/topic side effects", name, flush=True)

            # Confirm offset mutation changes actual subsequent delivery, not just
            # a success row or an admin readback.
            reset("replay-earliest", ["--to-earliest"])
            _, replay = cli("actual-replay", "share-consume", "--topic", topic, "--group", group,
                            "--max-messages", "6", "--timeout-ms", "10000")
            assert all(f"{i}.0" in replay for i in range(2, 8)), replay
            eventually("replay acknowledged", lambda: all(row["lag"] == 0 for row in query(
                "replay-readback", "share-groups", "describe", "--group", group, "--offsets")))
            reset("latest-before-consume", ["--to-latest"])
            _, empty = cli("actual-latest-no-replay", "share-consume", "--topic", topic, "--group", group,
                           "--timeout-ms", "1000")
            assert not any(f"{i}.0" in empty for i in range(2, 8)), empty
            eventually("after replay inactive", lambda: all(row["state"] == "Empty" for row in state("replay-empty")))
            for java in (False, True):
                label = "inactive-delete-" + str(java)
                seed(label + "-seed")
                before = offsets(label + "-before")
                if not java:
                    query(label + "-preview", "share-groups", "delete-offsets", "--group", group, "--topic", topic)
                    assert offsets(label + "-preview-unchanged") == before
                    query(label, "share-groups", "delete-offsets", "--group", group, "--topic", topic, "--execute")
                else:
                    f.java(label, "org.apache.kafka.tools.consumer.group.ShareGroupCommand", "--bootstrap-server", f.endpoint,
                           "--delete-offsets", "--group", group, "--topic", topic)
                assert offsets(label + "-actual") == {}, label
            print("PASS Share reset changes real replay; latest skips old records; native/Java delete removes offsets", flush=True)
            if args.extended:
                # KIP-1323: initialize an absent Share group from a real classic
                # consumer's exported commits, through existing --from-file.
                classic_group = "share-init-source-consumer"
                props = f.root / "classic-source.properties"
                props.write_text("group.protocol=classic\nauto.commit.interval.ms=100\n")
                consumer_log = (f.root / "classic-source.log").open("wb")
                consumer = subprocess.Popen([f.binary, "-b", f.endpoint, "--command-config", props,
                                             "consume", "--topic", topic, "--group", classic_group,
                                             "--from-beginning"], stdout=consumer_log, stderr=subprocess.STDOUT)
                eventually("actual classic commit 8", lambda: any(row["committed_offset"] == 8 for row in query(
                    "classic-source-commits", "groups", "describe", "--group", classic_group)))
                stop_consumer()
                eventually("classic source inactive", lambda: all(row["state"] == "Empty" for row in query(
                    "classic-source-state", "groups", "describe", "--group", classic_group, "--state")))
                _, exported = cli("classic-source-export", "groups", "reset-offsets", "--group", classic_group,
                                  "--topic", topic, "--to-current", "--dry-run", "--export")
                assert list(csv.reader(exported.splitlines())) == [[topic, "0", "8"]], exported
                path = f.root / "classic-commits.csv"
                path.write_text(exported)
                cli("append-init-proof", "produce", "--topic", topic, "--sync", data=b"init-proof\n")
                for java in (False, True):
                    group = "share-csv-initialized-" + str(java).lower()
                    label = "initialize-" + str(java)
                    before_groups = {row["group"] for row in query(label + "-groups-before", "share-groups", "list")}
                    before_topics = topics(label + "-topics-before")
                    assert group not in before_groups
                    reset(label + "-preview", ["--from-file", str(path)], java=java, dry=True, selection=[])
                    assert {row["group"] for row in query(label + "-groups-preview", "share-groups", "list")} == before_groups
                    assert topics(label + "-topics-preview") == before_topics
                    reset(label + "-execute", ["--from-file", str(path)], java=java, selection=[])
                    assert offsets(label + "-actual") == {(topic, 0): 8}
                    _, delivered = cli(label + "-delivery", "share-consume", "--topic", topic, "--group", group,
                                       "--max-messages", "1", "--timeout-ms", "10000")
                    assert "init-proof" in delivered and not any(f"{i}.0" in delivered for i in range(2, 8)), delivered
                    assert topics(label + "-topics-after") == before_topics
                    print("PASS Share CSV absent-group initialization", "java" if java else "native",
                          "from actual classic commit 8; first actual delivery is new offset 8", flush=True)
        finally:
            stop_consumer()
            (f.root / "share-consumer-cleanup.json").write_text(json.dumps({"process_reaped": consumer is None}))


if __name__ == "__main__":
    main()
