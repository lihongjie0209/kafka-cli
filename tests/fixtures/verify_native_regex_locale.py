#!/usr/bin/env python3
"""Real broker proof for Java-pattern discovery and selected native perf locales."""
import argparse
import base64
import json
from pathlib import Path
import queue
import signal
import subprocess
import threading
import time

from native_broker_fixture import BrokerFixture


def main(args):
    extra = ("offsets.topic.num.partitions=1\ngroup.initial.rebalance.delay.ms=0\n"
             "share.coordinator.state.topic.replication.factor=1\nshare.coordinator.state.topic.min.isr=1\n")
    with BrokerFixture(args.binary, args.kafka_home, args.keep, extra_properties=extra) as f:
        child = None
        reader = None
        lines = []
        pattern = r"(?=native-regex-(?:aa|bb)$)native-regex-([ab])\1"

        def create(topic):
            f.cli("create-" + topic, "-b", f.endpoint, "topics", "create", "--topic", topic,
                  "--partitions", "1", "--replication-factor", "1")

        def produce(topic, value):
            f.cli("produce-" + topic, "-b", f.endpoint, "produce", "--topic", topic, "--sync",
                  input=(value + "\n").encode())

        def expected_dates(locale, before, after):
            source = Path(__file__).with_name("PerfCalendarOracle.java")
            cases = f.root / (locale + ".tsv")
            cases.write_text("".join(f"{locale}\tUTC\t{stamp}\t'date='G yyyy MMMM\n"
                                     for stamp in [before, after]))
            _, encoded = f.run("oracle-" + locale, ["java", source, cases])
            return {base64.b64decode(value).decode() for value in encoded.splitlines()}

        def check_date(label, arguments, locale):
            before = time.time_ns() // 1_000_000
            _, text = f.cli(label, "-b", f.endpoint, *arguments,
                            "--date-format", "'date='G yyyy MMMM", "--date-locale", locale,
                            "--date-timezone", "UTC")
            after = time.time_ns() // 1_000_000
            expected = expected_dates(locale, before, after)
            assert any(value in text for value in expected), (label, text, expected)
            assert "date-format-error" not in text and "timeout (" not in text.lower(), (label, text)
            return text

        try:
            create("native-regex-aa")
            create("native-regex-aa-extra")
            produce("native-regex-aa", "first-aa")
            produce("native-regex-aa-extra", "must-not-appear")
            output = queue.Queue()
            stderr = (f.root / "dynamic-consumer.stderr").open("wb")
            command = [f.binary, "-b", f.endpoint, "consume", "--include", pattern,
                       "--group", "native-java-pattern-discovery", "--from-beginning", "--json",
                       "--timeout-ms", "15000", "--command-property", "metadata.max.age.ms=100",
                       "--command-property", "topic.metadata.refresh.interval.ms=100"]
            child = subprocess.Popen(command, stdout=subprocess.PIPE, stderr=stderr, text=True)

            def collect():
                for line in child.stdout:
                    output.put(line)
                output.put(None)

            reader = threading.Thread(target=collect, daemon=True)
            reader.start()

            def receive(topic, payload):
                deadline = time.monotonic() + 25
                while time.monotonic() < deadline:
                    line = output.get(timeout=max(0.01, deadline - time.monotonic()))
                    assert line is not None, ("consumer exited early", child.poll(), lines)
                    row = json.loads(line)
                    lines.append(row)
                    assert row["topic"] in {"native-regex-aa", "native-regex-bb"}, row
                    assert "must-not-appear" not in line, row
                    if row["topic"] == topic and row["value"] == payload:
                        return
                raise AssertionError(("discovery timeout", topic, lines))

            receive("native-regex-aa", "first-aa")
            # This topic does not exist when the subscription is established.
            create("native-regex-bb")
            produce("native-regex-bb", "second-bb")
            receive("native-regex-bb", "second-bb")
            child.send_signal(signal.SIGINT)
            assert child.wait(timeout=10) == 0
            reader.join(timeout=3)
            assert not reader.is_alive()
            stderr.close()
            (f.root / "dynamic-consumer.json").write_text(json.dumps(lines, indent=2))
            print("PASS real Java lookahead/backreference full matching and new-topic discovery", flush=True)

            text = check_date("classic-perf-locale", ["consumer-perf-test", "--include", pattern,
                              "--group", "regex-perf-proof", "--num-records", "2", "--timeout", "10000",
                              "--print-metrics"], "th-TH")
            assert "records-consumed:client-id=perf-consumer-client: 2" in text, text
            assert "bytes-consumed:client-id=perf-consumer-client: 17" in text, text
            group = "share-locale-proof"
            f.cli("share-earliest", "-b", f.endpoint, "configs", "alter", "--group", group,
                  "--add-config", "share.auto.offset.reset=earliest", "--execute")
            text = check_date("share-perf-locale", ["share-consumer-perf-test", "--topic", "native-regex-aa",
                              "--group", group, "--num-records", "1", "--timeout", "10000"], "ru-RU")
            rows = [line for line in text.splitlines() if line.startswith("date=")]
            assert rows and int(rows[-1].split(",")[5].strip()) == 1, text
            print("PASS actual classic/Share record consumption with locale output and JDK oracle", flush=True)
        finally:
            if child is not None and child.poll() is None:
                child.terminate()
                try:
                    child.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    child.kill()
                    child.wait()
            if reader is not None:
                reader.join(timeout=3)
            (f.root / "consumer-cleanup.json").write_text(json.dumps({
                "reaped": child is None or child.poll() is not None,
                "reader_stopped": reader is None or not reader.is_alive(),
            }))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True)
    parser.add_argument("--kafka-home", required=True)
    parser.add_argument("--keep", action="store_true")
    main(parser.parse_args())
