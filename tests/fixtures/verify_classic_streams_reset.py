#!/usr/bin/env python3
"""Classic StreamsResetter strategies on real Rust consumer commits/stale members."""
import argparse
import datetime
import json
from pathlib import Path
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
                        help="skip previously verified strategy matrix; check CSV/internal/force boundaries")
    parser.add_argument("--only-force", action="store_true",
                        help="check only active refusal and stale-member force after setup")
    args = parser.parse_args()
    with BrokerFixture(args.binary, args.kafka_home, keep=args.keep,
                       extra_properties="log.retention.ms=2592000000\n") as f:
        group = "native-classic-reset"
        input_topic = group + "-user-changelog"
        extra, middle = "classic-reset-extra", group + "-user-repartition"
        internal, retained = group + "-store-changelog", group + "-cache-repartition"
        output, foreign = group + "-output", "foreign-app-store-changelog"
        consumer = None
        consumer_log = None

        def cli(label, *command, data=None, success=True):
            code, text = f.cli(label, "-b", f.endpoint, "--timeout-ms", "5000", "--output", "json", *command, input=data, success=False)
            if success:
                assert code == 0, (label, code, text)
            return code, text

        def query(label, *command, data=None):
            _, text = cli(label, *command, data=data)
            result = json.loads(text)
            assert not result.get("errors"), (label, result)
            assert all(not row.get("error") for row in result["data"] if isinstance(row, dict)), (label, result)
            return result["data"]

        def eventually(label, check):
            last = None
            for _ in range(100):
                try:
                    value = check()
                    if value:
                        return value
                except AssertionError as error:
                    last = str(error)
                time.sleep(.2)
            raise AssertionError((label, last, f.root))

        def topics(label):
            return {row["name"] for row in query(label, "topics", "list")}

        def commits(label):
            return {(row["topic"], row["partition"]): row["committed_offset"] for row in query(label, "groups", "describe", "--group", group)}

        def members(label):
            return query(label, "groups", "describe", "--group", group, "--members")

        def seed(label):
            for topic, offset in [(input_topic, 5), (extra, 2), (middle, 1)]:
                query(label + "-" + topic, "groups", "reset-offsets", "--group", group,
                      "--topic", topic, "--to-offset", str(offset), "--execute")
            assert commits(label + "-readback") == {(input_topic, 0): 5, (extra, 0): 2, (middle, 0): 1}

        def ensure_internal(label):
            if internal not in topics(label + "-check"):
                query(label + "-create", "topics", "create", "--topic", internal, "--partitions", "1")
                cli(label + "-record", "produce", "--topic", internal, "--sync", data=b"internal-data\n")

        def start_consumer(label):
            nonlocal consumer, consumer_log
            props = f.root / "consumer.properties"
            props.write_text("group.protocol=classic\nsession.timeout.ms=60000\nheartbeat.interval.ms=1000\nauto.commit.interval.ms=100\n")
            consumer_log = (f.root / (label + ".log")).open("wb")
            consumer = subprocess.Popen([f.binary, "-b", f.endpoint, "--command-config", props,
                "consume", "--include", f"^({input_topic}|{extra}|{middle})$", "--group", group,
                "--from-beginning"], stdout=consumer_log, stderr=subprocess.STDOUT)
            def assigned():
                rows = members(label + "-members")
                return len(rows) == 1 and rows[0]["partitions"] == 3
            eventually(label + " assigned", assigned)
            eventually(label + " committed", lambda: commits(label + "-commits") == {(input_topic, 0): 10, (extra, 0): 4, (middle, 0): 3})

        def stop_consumer(kill=False):
            nonlocal consumer, consumer_log
            if consumer is not None:
                if kill:
                    consumer.kill()
                else:
                    consumer.send_signal(signal.SIGINT)
                try:
                    consumer.wait(timeout=15)
                except subprocess.TimeoutExpired:
                    consumer.kill()
                    consumer.wait()
                consumer = None
                consumer_log.close()
                consumer_log = None

        def reset(label, strategy, java=False, dry=False, force=False, inputs=None,
                  selected_internal=None, success=True):
            inputs = inputs or [input_topic]
            arguments = ["--application-id", group, "--input-topics", ",".join(inputs),
                         "--intermediate-topics", middle, "--internal-topics", selected_internal or internal, *strategy]
            if dry:
                arguments.append("--dry-run")
            if force:
                arguments.append("--force")
            if java:
                return f.java(label, "org.apache.kafka.tools.StreamsResetter", "--bootstrap-server", f.endpoint,
                              *arguments, success=success)
            return cli(label, "streams-application-reset", *arguments, success=success)

        try:
            for topic in (input_topic, extra, middle, internal, retained, output, foreign):
                query("create-" + topic, "topics", "create", "--topic", topic, "--partitions", "1")
            now = int(time.time() * 1000)
            day = 86_400_000
            stamps = [now - 10 * day + i * 3_600_000 for i in range(5)] + [now - 2 * day + i * 3_600_000 for i in range(5)]
            for index, timestamp in enumerate(stamps):
                cli(f"timestamp-record-{index}", "verifiable-producer", "--topic", input_topic,
                    "--max-messages", "1", "--message-create-time", str(timestamp), "--value-prefix", str(index))
            for topic, count in [(extra, 4), (middle, 3), (retained, 1), (output, 1), (foreign, 1)]:
                cli("seed-" + topic, "produce", "--topic", topic, "--sync", data=("value\n" * count).encode())
            trim = f.root / "trim.json"
            trim.write_text(json.dumps({"partitions": [{"topic": input_topic, "partition": 0, "offset": 2}]}))
            query("trim-input", "delete-records", "--offset-json-file", str(trim), "--execute")
            assert query("actual-low", "offsets", "--topic", input_topic, "--time", "earliest")[0]["offset"] == 2
            assert query("actual-high", "offsets", "--topic", input_topic, "--time", "latest")[0]["offset"] == 10
            start_consumer("real-initial-consumer")
            for java in (False, True):
                before_offsets, before_topics = commits("active-before"), topics("active-before-topics")
                code, text = reset("active-rejected-" + str(java), ["--to-earliest"], java=java, dry=True, success=False)
                assert code != 0 and "active" in text.lower(), (code, text)
                assert commits("active-after") == before_offsets and topics("active-after-topics") == before_topics
            stop_consumer()
            eventually("initial inactive", lambda: not members("initial-inactive-members"))

            csv = f.root / "valid.csv"
            csv.write_text(f"{input_topic},0,7\n{extra},0,3\n")
            high_csv = f.root / "high.csv"
            high_csv.write_text(f"{input_topic},0,999\n{extra},0,999\n")
            target_date = datetime.datetime.fromtimestamp(stamps[7] / 1000, datetime.timezone.utc).isoformat(timespec="milliseconds")
            cases = [("default", [], 2, None), ("earliest", ["--to-earliest"], 2, None),
                ("latest", ["--to-latest"], 10, None), ("exact", ["--to-offset", "4"], 4, None),
                ("low-clamp", ["--to-offset", "0"], 2, None), ("high-clamp", ["--to-offset", "999"], 10, None),
                ("shift-plus", ["--shift-by", "3"], 8, None), ("shift-minus", ["--shift-by", "-2"], 3, None),
                ("shift-low", ["--shift-by", "-99"], 2, None), ("shift-high", ["--shift-by", "99"], 10, None),
                ("datetime", ["--to-datetime", target_date], 7, None),
                ("duration-middle", ["--by-duration", "P5D"], 5, None),
                ("duration-latest", ["--by-duration", "PT0S"], 10, None),
                ("csv", ["--from-file", str(csv)], 7, 3),
                ("csv-high", ["--from-file", str(high_csv)], 10, 4)]
            for name, strategy, expected, expected_extra in ([] if args.only_boundaries or args.only_force else cases):
                inputs = [input_topic, extra] if expected_extra is not None else [input_topic]
                for java in (False, True):
                    label = name + ("-java" if java else "-rust")
                    seed(label)
                    ensure_internal(label)
                    before_offsets, before_topics = commits(label + "-before"), topics(label + "-topics-before")
                    _, preview = reset(label + "-preview", strategy, java=java, dry=True, inputs=inputs)
                    assert commits(label + "-preview-offsets") == before_offsets and topics(label + "-preview-topics") == before_topics
                    if not java:
                        rows = json.loads(preview)["data"]
                        assert next(row["offset"] for row in rows if row["resource"] == input_topic) == expected, (name, rows)
                    reset(label + "-execute", strategy, java=java, inputs=inputs)
                    after = commits(label + "-actual")
                    assert after == {(input_topic, 0): expected, (extra, 0): expected_extra if expected_extra is not None else 2, (middle, 0): 3}, (label, after)
                    eventually(label + " delete metadata", lambda: internal not in topics(label + "-deleted-topics"))
                    assert before_topics - {internal} == topics(label + "-preserved-topics"), label
                print("PASS native/Java classic reset strategy", name, "dry-run/commits/intermediate-end/allowlist", flush=True)

            invalid = [("bad-columns", f"{input_topic},0\n", [input_topic]),
                       ("bad-number", f"{input_topic},0,nope\n", [input_topic]),
                       ("empty", "", [input_topic]),
                       ("missing-input", f"{input_topic},0,7\n", [input_topic, extra]),
                       ("outside-scope", f"{input_topic},0,7\n{foreign},0,0\n", [input_topic]),
                       ("outside-partition", f"{input_topic},0,7\n{input_topic},99,0\n", [input_topic]),
                       ("intermediate-row", f"{input_topic},0,7\n{middle},0,1\n", [input_topic])]
            for name, contents, inputs in ([] if args.only_force else invalid):
                path = f.root / (name + ".csv")
                path.write_text(contents)
                for java in (True, False):
                    seed(name)
                    ensure_internal(name)
                    before_offsets, before_topics = commits(name + "-before"), topics(name + "-topics-before")
                    code, text = reset(name + "-" + str(java), ["--from-file", str(path)], java=java, inputs=inputs, success=False)
                    assert code != 0, (name, java, text)
                    assert commits(name + "-unchanged") == before_offsets and topics(name + "-unchanged-topics") == before_topics
                print("PASS invalid CSV zero offset/topic side effects", name, flush=True)

            # Native's existing strict CSV validation additionally rejects duplicate
            # keys and negative offsets; do not claim Java's last-wins/clamp parser
            # rejects these too.
            native_invalid = [("duplicate-conflict", f"{input_topic},0,7\n{input_topic},0,8\n"),
                              ("negative-offset", f"{input_topic},0,-1\n")]
            for name, contents in ([] if args.only_force else native_invalid):
                path = f.root / (name + ".csv")
                path.write_text(contents)
                seed(name)
                ensure_internal(name)
                before_offsets, before_topics = commits(name + "-before"), topics(name + "-topics-before")
                code, _ = reset(name, ["--from-file", str(path)], success=False)
                assert code != 0
                assert commits(name + "-unchanged") == before_offsets and topics(name + "-unchanged-topics") == before_topics
                print("PASS native strict CSV zero offset/topic side effects", name, flush=True)

            for java in (() if args.only_force else (False, True)):
                seed("bad-internal")
                ensure_internal("bad-internal")
                before_offsets, before_topics = commits("bad-internal-before"), topics("bad-internal-topics")
                code, _ = reset("bad-internal-" + str(java), ["--to-earliest"], java=java, selected_internal=foreign, success=False)
                assert code != 0 and topics("bad-internal-after-topics") == before_topics
                after = commits("bad-internal-after")
                if java:
                    # Original validates the internal allowlist only after offset
                    # commits. Native deliberately validates before both writes.
                    assert after == {(input_topic, 0): 2, (extra, 0): 2, (middle, 0): 3}
                else:
                    assert after == before_offsets
            if not args.only_force:
                print("PASS internal allowlist native atomic refusal; Java late-validation differential", flush=True)

            for java in (False, True):
                for dry in (True, False):
                    label = f"force-{java}-{dry}"
                    ensure_internal(label)
                    start_consumer(f"stale-{java}-{dry}")
                    consumer.send_signal(signal.SIGSTOP)
                    before_offsets, before_topics = commits(label + "-before"), topics(label + "-topics")
                    reset(label, ["--to-earliest"], java=java, dry=dry, force=True)
                    eventually("force evicts actual member", lambda: not members(label + "-members"))
                    stop_consumer(kill=True)
                    if dry:
                        assert commits(label + "-unchanged") == before_offsets and topics(label + "-unchanged-topics") == before_topics
                    else:
                        assert commits(label + "-actual") == {(input_topic, 0): 2, (extra, 0): 4, (middle, 0): 3}
                        eventually("force deleted allowed topic", lambda: internal not in topics(label + "-deleted-topics"))
                        assert topics(label + "-preserved-topics") == before_topics - {internal}
                    print("PASS force actual stale-member eviction", "java" if java else "rust", "dry-run" if dry else "execute", flush=True)
        finally:
            stop_consumer(kill=True)


if __name__ == "__main__":
    main()
