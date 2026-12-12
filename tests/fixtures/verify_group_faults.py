#!/usr/bin/env python3
"""Finite Kafka 4.4 group authorization faults with real Java/state oracles."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import time

from native_broker_fixture import BrokerFixture


class AuthorizedFixture(BrokerFixture):
    def __enter__(self):
        try:
            self.endpoint = f"127.0.0.1:{self.port()}"
            self.restricted_endpoint = f"127.0.0.1:{self.port()}"
            controller = self.port()
            (self.root / "log4j2.xml").write_text('<Configuration><Appenders><Console name="console"><PatternLayout pattern="%d %p %c %m%n"/></Console></Appenders><Loggers><Root level="warn"><AppenderRef ref="console"/></Root></Loggers></Configuration>')
            self.bob = self.root / "bob.properties"
            self.bob.write_text('security.protocol=SASL_PLAINTEXT\nsasl.mechanism=PLAIN\nsasl.username=bob\nsasl.password=group-fixture-secret\n')
            self.java_bob = self.root / "bob-java.properties"
            self.java_bob.write_text('security.protocol=SASL_PLAINTEXT\nsasl.mechanism=PLAIN\nsasl.jaas.config=org.apache.kafka.common.security.plain.PlainLoginModule required username="bob" password="group-fixture-secret";\n')
            config = self.root / "server.properties"
            config.write_text(f"""process.roles=broker,controller
node.id=1
controller.quorum.voters=1@127.0.0.1:{controller}
controller.listener.names=CONTROLLER
listeners=PLAINTEXT://{self.endpoint},RESTRICTED://{self.restricted_endpoint},CONTROLLER://127.0.0.1:{controller}
advertised.listeners=PLAINTEXT://{self.endpoint},RESTRICTED://{self.restricted_endpoint}
listener.security.protocol.map=PLAINTEXT:PLAINTEXT,RESTRICTED:SASL_PLAINTEXT,CONTROLLER:PLAINTEXT
inter.broker.listener.name=PLAINTEXT
sasl.enabled.mechanisms=PLAIN
listener.name.restricted.plain.sasl.jaas.config=org.apache.kafka.common.security.plain.PlainLoginModule required user_bob="group-fixture-secret";
authorizer.class.name=org.apache.kafka.metadata.authorizer.StandardAuthorizer
super.users=User:ANONYMOUS
allow.everyone.if.no.acl.found=false
log.dirs={self.root / 'data'}
offsets.topic.replication.factor=1
offsets.topic.num.partitions=1
group.initial.rebalance.delay.ms=0
""")
            self.cli("format", "storage", "format", "--config", config, "--cluster-id", "MkU3OEVBNTcwNTJENDM2Qk", "--release-version", "4.4-IV0")
            with (self.root / "broker.log").open("wb") as log:
                self.broker = subprocess.Popen(self.java_args("kafka.Kafka", config), stdout=log, stderr=subprocess.STDOUT)
            deadline = time.monotonic() + 90
            while time.monotonic() < deadline:
                code, _ = self.cli("ready", "-b", self.endpoint, "--timeout-ms", "1000", "topics", "list", success=False)
                if code == 0:
                    (self.root / "binary-sha256.txt").write_text(hashlib.sha256(self.binary.read_bytes()).hexdigest() + "\n")
                    return self
                assert self.broker.poll() is None, "owned broker exited"
                time.sleep(0.2)
            raise AssertionError("authorized broker readiness deadline")
        except BaseException:
            self.close()
            raise

    def close(self):
        super().close()
        (self.root / "owned-process.json").write_text(json.dumps({
            "pid": self.broker.pid if self.broker else None,
            "exit_code": self.broker.returncode if self.broker else None,
            "endpoint": getattr(self, "endpoint", None),
            "restricted_endpoint": getattr(self, "restricted_endpoint", None),
        }))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True)
    parser.add_argument("--kafka-home", required=True)
    parser.add_argument("--case", choices=["all", "groups", "offsets"], default="all")
    args = parser.parse_args()
    with AuthorizedFixture(args.binary, args.kafka_home, keep=True) as fixture:
        root = fixture.root
        print("evidence directory:", root, flush=True)
        issues = []
        evidence = {}

        def check(condition, message):
            if not condition:
                issues.append(message)

        def invoke(label, command, data=None, success=True):
            result = subprocess.run(list(map(str, command)), input=data, capture_output=True, text=True, timeout=45)
            (root / (label + ".stdout")).write_text(result.stdout)
            (root / (label + ".stderr")).write_text(result.stderr)
            assert "group-fixture-secret" not in result.stdout + result.stderr, "credential disclosure"
            if success:
                assert result.returncode == 0, (label, result.returncode, result.stdout, result.stderr)
            evidence[label] = {"exit_code": result.returncode}
            return result

        def native(label, *command, restricted=False, success=True, data=None):
            options = [fixture.binary, "-b", fixture.restricted_endpoint if restricted else fixture.endpoint,
                       "--timeout-ms", "8000", "--output", "json"]
            if restricted:
                options += ["--command-config", fixture.bob]
            return invoke(label, [*options, *command], data=data, success=success)

        def rows(label, *command):
            document = json.loads(native(label, *command).stdout)
            assert not document["errors"], document
            return document["data"]

        def original(label, *command):
            return invoke(label, fixture.java_args("org.apache.kafka.tools.consumer.group.ConsumerGroupCommand",
                          "--bootstrap-server", fixture.restricted_endpoint, "--command-config", fixture.java_bob, *command), success=False)

        def offsets(label, group):
            return {(row["topic"], row["partition"]): row["committed_offset"]
                    for row in rows(label, "groups", "describe", "--group", group)}

        def seed(label, group, topic):
            native(label, "consume", "--topic", topic, "--group", group, "--from-beginning", "--max-messages", "5",
                   "--command-property", "group.protocol=classic")
            deadline = time.monotonic() + 15
            while time.monotonic() < deadline:
                if offsets(label + "-commits", group).get((topic, 0)) == 5:
                    return
                time.sleep(0.2)
            raise AssertionError((label, "real consumer did not commit offset5"))

        def grant(resource, name, *operations):
            command = ["acls", "add", resource, name, "--allow-principal", "User:bob", "--execute"]
            for operation in operations:
                command += ["--operation", operation]
            rows("grant-" + name, *command)

        allowed, denied = "fault-topic-allowed", "fault-topic-denied"
        for topic in [allowed, denied]:
            rows("create-" + topic, "topics", "create", "--topic", topic, "--partitions", "1", "--replication-factor", "1")
            native("produce-" + topic, "produce", "--topic", topic, "--sync", data="".join(f"{topic}-{i}\n" for i in range(5)))
        grant("--topic", allowed, "Read")
        grant("--topic", denied, "Describe")

        if args.case in ["all", "groups"]:
            permitted, forbidden = "fault-group-allowed", "fault-group-denied"
            for group in [permitted, forbidden]:
                seed("seed-" + group, group, allowed)
            grant("--group", permitted, "Describe", "Delete")
            before = offsets("forbidden-baseline", forbidden)
            java = original("java-mixed-describe", "--describe", "--state", "--group", permitted, "--group", forbidden)
            actual = native("native-mixed-describe", "groups", "describe", "--state", "--group", permitted,
                            "--group", forbidden, restricted=True, success=False)
            assert "authorization" in (java.stdout + java.stderr).lower(), java.stdout + java.stderr
            check("authorization" in (actual.stdout + actual.stderr).lower(), "A mixed describe hid authorization error")
            if permitted in java.stdout:
                check(permitted in actual.stdout, "A mixed describe lost authorized group present in official output")
            preview = native("native-mixed-delete-preview", "groups", "delete", "--group", permitted, "--group", forbidden,
                             restricted=True)
            assert all(row["status"] == "PREVIEW" for row in json.loads(preview.stdout)["data"])
            assert offsets("preview-forbidden-readback", forbidden) == before
            assert offsets("preview-permitted-readback", permitted) == before
            original("java-mixed-delete", "--delete", "--group", permitted, "--group", forbidden)
            assert offsets("java-forbidden-readback", forbidden) == before
            assert permitted not in {row["group"] for row in rows("java-delete-list", "groups", "list")}
            seed("reseed-permitted", permitted, allowed)
            actual = native("native-mixed-delete", "groups", "delete", "--group", permitted, "--group", forbidden,
                            "--execute", restricted=True, success=False)
            result = {row["group"]: row for row in json.loads(actual.stdout)["data"]}
            check(result[permitted]["status"] == "DELETED" and result[forbidden]["status"] == "FAILED"
                  and result[forbidden]["error"], "A mixed deletion hid group denial")
            assert offsets("native-forbidden-readback", forbidden) == before
            assert permitted not in {row["group"] for row in rows("native-delete-list", "groups", "list")}
            print("CHECK A mixed group describe/delete and exact administrator side effects", flush=True)

        if args.case in ["all", "offsets"]:
            group = "fault-offset-mixed"
            grant("--group", group, "Describe", "Delete")
            for topic in [allowed, denied]:
                seed("seed-mixed-" + topic, group, topic)
            baseline = offsets("mixed-offsets-baseline", group)
            assert baseline == {(allowed, 0): 5, (denied, 0): 5}, baseline
            native("native-mixed-offset-preview", "groups", "delete-offsets", "--group", group,
                   "--topic", allowed + ":0", "--topic", denied + ":0", restricted=True)
            assert offsets("offset-preview-readback", group) == baseline
            original("java-mixed-offset-delete", "--delete-offsets", "--group", group, "--topic", allowed + ":0", "--topic", denied + ":0")
            assert offsets("java-offset-delete-readback", group) == {(denied, 0): 5}
            rows("restore-allowed-offset", "groups", "reset-offsets", "--group", group, "--topic", allowed + ":0",
                 "--to-offset", "5", "--execute")
            assert offsets("native-offset-baseline", group) == baseline
            actual = native("native-mixed-offset-delete", "groups", "delete-offsets", "--group", group,
                            "--topic", allowed + ":0", "--topic", denied + ":0", "--execute", restricted=True, success=False)
            document = json.loads(actual.stdout)
            result = {row["topic"]: row for row in document["data"]}
            check(result[allowed]["status"] == "DELETED" and result[denied]["status"] == "FAILED"
                  and result[denied]["error"], "B partition authorization error hidden or labeled DELETED")
            assert offsets("native-offset-delete-readback", group) == {(denied, 0): 5}
            print("CHECK B mixed topic authorization and exact administrator offset readbacks", flush=True)
        (root / "results.json").write_text(json.dumps({"cases": evidence, "issues": issues}, indent=2))
        assert not issues, issues
        print("PASS finite group authorization cases", flush=True)


if __name__ == "__main__":
    main()
