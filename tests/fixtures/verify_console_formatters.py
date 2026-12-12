#!/usr/bin/env python3
"""Native built-in formatter routing on actual classic and Share records."""
import argparse
import base64
import json
from pathlib import Path
import struct
import subprocess
import time

from native_broker_fixture import BrokerFixture


def main(args):
    extra = ("offsets.topic.num.partitions=1\ngroup.initial.rebalance.delay.ms=0\n"
             "share.coordinator.state.topic.replication.factor=1\nshare.coordinator.state.topic.min.isr=1\n")
    with BrokerFixture(args.binary, args.kafka_home, args.keep, extra_properties=extra) as f:
        def create(topic, key, value):
            f.cli("create-" + topic, "-b", f.endpoint, "topics", "create", "--topic", topic,
                  "--partitions", "1", "--replication-factor", "1")
            f.cli("produce-" + topic, "-b", f.endpoint, "produce", "--topic", topic, "--sync",
                  "--parse-key", "--key-separator", "|", input=key + b"|" + value + b"\n")

        def consume(label, topic, formatter, share=False, group=None, success=True, extra=(), idle=10000):
            options = [f.binary, "-b", f.endpoint, "share-consume" if share else "consume",
                       "--topic", topic, "--max-messages", "1", "--timeout-ms", str(idle),
                       "--formatter", formatter]
            if share or group:
                options += ["--group", group]
            else:
                options += ["--partition", "0", "--offset", "earliest"]
            if group and not share:
                options += ["--from-beginning", "--command-property", "enable.auto.commit=true",
                            "--command-property", "auto.commit.interval.ms=50"]
            result = subprocess.run([*map(str, options), *map(str, extra)], stdout=subprocess.PIPE,
                                    stderr=subprocess.PIPE, timeout=35)
            (f.root / (label + ".stdout")).write_bytes(result.stdout)
            (f.root / (label + ".stderr")).write_bytes(result.stderr)
            if success:
                assert result.returncode == 0, (label, result.returncode, result.stderr)
            else:
                assert result.returncode != 0, (label, "accepted malformed record", result.stdout)
            return result

        def query(label, *options):
            _, text = f.cli(label, "-b", f.endpoint, "--output", "json", *options)
            result = json.loads(text)
            assert not result.get("errors"), result
            return result["data"]

        def eventually(label, predicate):
            deadline = time.monotonic() + 12
            while time.monotonic() < deadline:
                if predicate():
                    return
                time.sleep(.1)
            raise AssertionError(label)

        modern = "org.apache.kafka.tools.consumer."
        key = struct.pack(">hh", 1, 1) + b"g" + struct.pack(">h", 1) + b"t" + struct.pack(">i", 0)
        value = struct.pack(">hq hq", 0, 7, 0, 11)
        create("formatter-coordinator", key, value)
        create("formatter-malformed", key, b"\0")
        create("formatter-text", b"key", b"value")
        create("formatter-typed", struct.pack(">i", 42), b"value")

        result = consume("offset-json", "formatter-coordinator", modern + "OffsetsMessageFormatter")
        record = json.loads(result.stdout)
        assert record["key"] == {"type": 1, "data": {"group": "g", "topic": "t", "partition": 0}}, record
        assert record["value"]["data"]["offset"] == 7 and record["value"]["data"]["commitTimestamp"] == 11, record
        legacy = "kafka.coordinator.group.GroupMetadataManager$OffsetsMessageFormatter"
        result = consume("offset-legacy", "formatter-coordinator", legacy)
        assert result.stdout == b"[g,t,0]::OffsetAndMetadata(offset=7, leaderEpoch=Optional.empty, metadata=, commitTimestamp=11, expireTimestamp=None)\n", result.stdout
        filtered = consume("group-filter", "formatter-coordinator", modern + "GroupMetadataMessageFormatter")
        assert not filtered.stdout
        rejected = consume("malformed", "formatter-malformed", modern + "OffsetsMessageFormatter", success=False)
        assert not rejected.stdout and b"Could not read record at offset 0" in rejected.stderr
        skipped = consume("malformed-skipped", "formatter-malformed", modern + "OffsetsMessageFormatter",
                          extra=["--skip-message-on-error"])
        assert not skipped.stdout and b"skipping this message" in skipped.stderr
        print("PASS real coordinator output, legacy text, filtering and nonpartial malformed/skip behavior", flush=True)

        for class_name in [modern + "NoOpMessageFormatter", "kafka.tools.NoOpMessageFormatter"]:
            group = "noop-" + ("modern" if class_name.startswith("org.") else "legacy")
            result = consume(group, "formatter-text", class_name, group=group,
                             extra=["--key-deserializer", "custom.NoSuchDeserializer"])
            assert not result.stdout
            eventually(group + " committed consumption", lambda: any(
                row["topic"] == "formatter-text" and row["committed_offset"] == 1
                for row in query(group + "-offsets", "groups", "describe", "--group", group)))
        for class_name in [modern + "LoggingMessageFormatter", "kafka.tools.LoggingMessageFormatter"]:
            result = consume("logging-" + class_name, "formatter-text", class_name)
            assert result.stdout == b"value\n", result.stdout
            assert b"CreateTime:" in result.stderr and b"key:key, value:value" in result.stderr, result.stderr
        print("PASS actual NoOp records committed and Logging retains default stdout plus raw log payload", flush=True)

        properties = f.root / "formatter.properties"
        properties.write_text("print.key=true\nkey.deserializer=org.apache.kafka.common.serialization.StringDeserializer\n")
        integer = "org.apache.kafka.common.serialization.IntegerDeserializer"
        string = "org.apache.kafka.common.serialization.StringDeserializer"
        options = ["--formatter-config", properties, "--key-deserializer", integer]
        result = consume("file-cli-order", "formatter-typed", modern + "DefaultMessageFormatter", extra=options)
        assert result.stdout == b"42\tvalue\n", result.stdout
        result = consume("new-property-order", "formatter-typed", modern + "DefaultMessageFormatter",
                         extra=[*options, "--formatter-property", "key.deserializer=" + string])
        assert result.stdout == b"\0\0\0*\tvalue\n", result.stdout
        result = consume("old-property-order", "formatter-typed", "kafka.tools.DefaultMessageFormatter",
                         extra=[*options, "--formatter-property", "key.deserializer=" + string])
        assert result.stdout == b"42\tvalue\n", result.stdout
        print("PASS native CLI file/argument/property precedence for both official formatter generations", flush=True)

        # Test-only Java producer delivers arbitrary bytes without changing the
        # native line reader or mistaking LF/invalid UTF-8 for record boundaries.
        fixtures = Path(__file__).resolve().parent
        classes = f.root / "formatter-producer"
        classes.mkdir()
        libraries = str(Path(args.kafka_home).resolve() / "libs" / "*")
        subprocess.run(["javac", "-proc:none", "-cp", libraries, "-d", str(classes),
                        str(fixtures / "FormatterRecordProducer.java")], check=True, timeout=45)
        for family in ["mirror", "remote"]:
            corpus = json.loads((fixtures / ("console_formatter_" + family + "_official_corpus.json")).read_text())
            selected = {}
            for case in corpus["cases"]:
                if not case["error"] and case["stdout"]:
                    selected.setdefault(case["formatter"], case)
            for index, case in enumerate(selected.values()):
                topic = "formatter-" + family + "-" + str(index)
                f.cli("create-" + topic, "-b", f.endpoint, "topics", "create", "--topic", topic,
                      "--partitions", "1", "--replication-factor", "1")
                subprocess.run(["java", "-Xmx128m", "-XX:ActiveProcessorCount=2", "-cp",
                                str(classes) + ":" + libraries, "FormatterRecordProducer", f.endpoint,
                                topic, case["key"] or "null", case["value"]], check=True, timeout=30,
                               stdout=subprocess.PIPE, stderr=subprocess.PIPE)
                result = consume(topic, topic, case["formatter"])
                expected = base64.b64decode(case["stdout"])
                if family == "remote":
                    expected = expected.replace(b"offset: 7,", b"offset: 0,", 1)
                assert result.stdout == expected, (topic, result.stdout, expected)
        print("PASS actual binary MirrorMaker and remote metadata formatter consumption", flush=True)

        for label, formatter, topic in [("share-offset", modern + "OffsetsMessageFormatter", "formatter-coordinator"),
                                        ("share-noop", modern + "NoOpMessageFormatter", "formatter-text")]:
            f.cli(label + "-earliest", "-b", f.endpoint, "configs", "alter", "--group", label,
                  "--add-config", "share.auto.offset.reset=earliest", "--execute")
            result = consume(label, topic, formatter, share=True, group=label)
            if label == "share-offset":
                assert json.loads(result.stdout)["value"]["data"]["offset"] == 7
            else:
                assert not result.stdout
            eventually(label + " acknowledged", lambda: any(row["topic"] == topic and row["lag"] == 0
                for row in query(label + "-offsets", "share-groups", "describe", "--group", label, "--offsets")))
            again = consume(label + "-no-replay", topic, modern + "DefaultMessageFormatter", share=True, group=label,
                            idle=1000)
            assert not again.stdout
        print("PASS real Share specialized/NoOp routing, acknowledgements and no replay", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True)
    parser.add_argument("--kafka-home", required=True)
    parser.add_argument("--keep", action="store_true")
    main(parser.parse_args())
