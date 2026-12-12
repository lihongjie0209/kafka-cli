#!/usr/bin/env python3
"""Small real-broker/native-binary charset acceptance, with Java only as oracle."""
import argparse
import base64
import hashlib
import json
import os
from pathlib import Path
import subprocess

from native_broker_fixture import BrokerFixture


def main(args):
    samples = [
        ("Cp037", "c1c2c3"), ("ebcdic-us-037+euro", "c19f"),
        ("UTF_32LE_BOM", "fffe000042f60100"), ("UTF-32BE", "0000d800"),
        ("x-UTF-16LE-BOM", "feff0041"), ("CESU-8", "eda0bdedb982"),
        ("GB18030", "81308130"), ("x-EUC-TW", "8ea2a1a1"),
        ("x-IBM930", "c10e42410fc2"), ("ISO-2022-CN", "1b2429470e1b4e0e0f5c7e"),
        ("x-ISO-2022-CN-CNS", "1b2429470e1b4e21215c7e"),
        ("x-ISCII91", "a1e9e8e9"), ("x-JISAutoDetect", "a4a2a4a4"),
        ("x-JISAutoDetect", "a4a2"),
    ]
    with BrokerFixture(args.binary, args.kafka_home, args.keep, release_version="4.4-IV2",
                       extra_properties="num.network.threads=2\nnum.io.threads=2\n") as broker:
        home = Path(args.kafka_home).resolve()
        libraries = str(home / "libs" / "*")
        classes = broker.root / "producer-classes"
        classes.mkdir()
        subprocess.run(["javac", "-J-Xmx128m", "-J-XX:ActiveProcessorCount=2", "-proc:none",
                        "-cp", libraries, "-d", str(classes),
                        str(Path(__file__).with_name("FormatterRecordProducer.java"))], check=True, timeout=30)
        clean_env = dict(os.environ, PATH="")
        for name in ("JAVA_HOME", "CLASSPATH", "KAFKA_HOME", "KAFKA_OPERATIONS_TEST_HOME"):
            clean_env.pop(name, None)
        proof = {"binary_sha256": hashlib.sha256(broker.binary.read_bytes()).hexdigest(),
                 "native_environment": {"PATH": "", "JAVA_HOME": None, "CLASSPATH": None},
                 "oracle_jar_sha256": hashlib.sha256((home / "libs" / "kafka-clients-4.4.0.jar").read_bytes()).hexdigest(),
                 "cases": []}

        def run(label, command, env=None):
            result = subprocess.run(list(map(str, command)), stdout=subprocess.PIPE,
                                    stderr=subprocess.PIPE, env=env, timeout=35)
            (broker.root / (label + ".stdout")).write_bytes(result.stdout)
            (broker.root / (label + ".stderr")).write_bytes(result.stderr)
            return result

        def consume(topic, encoding, native):
            default = "org.apache.kafka.tools.consumer.DefaultMessageFormatter"
            string = "org.apache.kafka.common.serialization.StringDeserializer"
            common = ["--topic", topic, "--partition", "0", "--offset", "0", "--max-messages", "1",
                      "--timeout-ms", "10000", "--formatter", default]
            flag = "--formatter-property"
            properties = [flag, "value.deserializer=" + string,
                          flag, "value.deserializer.deserializer.encoding=" + encoding]
            command = ([broker.binary, "-b", broker.endpoint, "consume"] if native else
                       broker.java_args("org.apache.kafka.tools.consumer.ConsoleConsumer",
                                        "--bootstrap-server", broker.endpoint))
            return run(("native-" if native else "java-") + topic, [*command, *common, *properties],
                       clean_env if native else None)

        for index, (encoding, payload) in enumerate(samples):
            topic = "charset-live-" + str(index)
            broker.cli("create-" + topic, "-b", broker.endpoint, "topics", "create", "--topic", topic,
                       "--partitions", "1", "--replication-factor", "1")
            value = bytes.fromhex(payload)
            producer = run("produce-" + topic, ["java", "-Xmx128m", "-XX:ActiveProcessorCount=2",
                           "-cp", str(classes) + ":" + libraries, "FormatterRecordProducer",
                           broker.endpoint, topic, "null", base64.b64encode(value).decode()])
            assert producer.returncode == 0, (topic, producer.stderr)
            expected, actual = consume(topic, encoding, False), consume(topic, encoding, True)
            assert expected.returncode == actual.returncode == 0, (topic, expected.stderr, actual.stderr)
            assert actual.stdout == expected.stdout, (topic, encoding, actual.stdout, expected.stdout)
            proof["cases"].append({"encoding": encoding, "payload_hex": payload,
                                   "stdout_base64": base64.b64encode(actual.stdout).decode(), "passed": True})
            print("PASS real broker native PATH-empty / official ConsoleConsumer", encoding, flush=True)
        for encoding in ("replacement", "x-user-defined", "UTF-8 "):
            expected, actual = consume("charset-live-0", encoding, False), consume("charset-live-0", encoding, True)
            # The official formatter catches deserializer initialization errors,
            # logs them, then continues with raw bytes and success status.
            # Native charset configuration deliberately rejects that fallback.
            assert expected.returncode == 0, (encoding, expected.stderr)
            assert b"Unable to instantiate a deserializer" in expected.stdout, (encoding, expected.stdout)
            assert expected.stdout.endswith(bytes.fromhex(samples[0][1]) + b"\n"), (encoding, expected.stdout)
            assert actual.returncode != 0, (encoding, actual.stdout, actual.stderr)
            assert not actual.stdout and b"panicked at" not in actual.stderr, (encoding, actual.stdout, actual.stderr)
            proof["cases"].append({"encoding": encoding, "native_rejected": True,
                                   "official_wrapper_logged_error_and_returned_raw_success": True})
            print("PASS native early rejection / official logged raw fallback", repr(encoding), flush=True)
        (broker.root / "charset-live-proof.json").write_text(json.dumps(proof, indent=2) + "\n")
        print("PASS live charset binary sha256", proof["binary_sha256"], flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", required=True)
    parser.add_argument("--kafka-home", required=True)
    parser.add_argument("--keep", action="store_true")
    main(parser.parse_args())
