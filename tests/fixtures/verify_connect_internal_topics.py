#!/usr/bin/env python3
"""Real native Connect internal-topic creation vs the official Kafka 4.4 tool."""
import argparse
import json
from pathlib import Path
import subprocess
import time
from native_broker_fixture import BrokerFixture


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True)
    parser.add_argument("--kafka-home", required=True)
    parser.add_argument("--keep", action="store_true")
    args = parser.parse_args()
    with BrokerFixture(args.binary, args.kafka_home, args.keep) as f:
        def query(label, *command):
            _, output = f.cli(label, "-b", f.endpoint, "--output", "json", *command)
            document = json.loads(output)
            assert not document.get("errors"), (label, document)
            assert all(not row.get("error") for row in document["data"] if isinstance(row, dict)), (label, document)
            return document["data"]

        def topics(label):
            return {row["name"] for row in query(label, "topics", "list")}

        def worker(label, prefix, extra="", bootstrap=None):
            path = f.root / (label + ".properties")
            path.write_text(f"bootstrap.servers={bootstrap or f.endpoint}\n"
                            f"offset.storage.topic={prefix}-offset\nconfig.storage.topic={prefix}-config\n"
                            f"status.storage.topic={prefix}-status\n"
                            "offset.storage.replication.factor=1\nconfig.storage.replication.factor=1\n"
                            "status.storage.replication.factor=1\ndefault.api.timeout.ms=10000\nrequest.timeout.ms=5000\n"
                            "plugin.path=/deliberately/not/a/loaded/plugin\n" + extra)
            return path

        def create(label, path, java=False, success=True, output_format="json"):
            if java:
                return f.java(label, "org.apache.kafka.tools.ConnectInternalTopics", "create", "--worker-config", path, success=success)
            result = subprocess.run([f.binary, "--output", output_format, "connect-internal-topics", "create", "--worker-config", path],
                                    stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, timeout=45)
            (f.root / (label + ".stdout")).write_text(result.stdout)
            (f.root / (label + ".stderr")).write_text(result.stderr)
            assert "connect-fixture-secret" not in result.stdout + result.stderr, "credential leak"
            if success:
                assert result.returncode == 0, (label, result.returncode, result.stdout, result.stderr)
            return result.returncode, result.stdout

        def statuses(output, java, expected):
            if java:
                phrase = {"CREATED": "Created internal topic:", "EXISTS": "Internal topic already exists:"}[expected]
                assert output.count(phrase) == 3, output
            else:
                document = json.loads(output)
                assert document["command"] == "connect-internal-topics.create" and not document["errors"], document
                assert [row["status"] for row in document["data"]] == [expected] * 3, document

        def settings(label, topic):
            return {row["name"]: row["value"] for row in query(label, "configs", "describe", "--entity-type", "topics", "--entity-name", topic)}

        def assignment(label, topic):
            # CreateTopics completion precedes propagation to broker Metadata.
            # Wait for visibility, then retain all assignment/config assertions.
            deadline = time.monotonic() + 10
            while topic not in topics(label + "-visibility"):
                assert time.monotonic() < deadline, (label, "metadata propagation timeout", topic)
                time.sleep(0.1)
            return sorted((row["partition"], row["replicas"]) for row in query(label, "topics", "describe", "--topic", topic))

        for java in (False, True):
            name = "original" if java else "native"
            prefix = "CoNnEcT-" + name
            path = worker(name, prefix, "config.storage.partitions=9\noffset.storage.cleanup.policy=delete\n"
                          "offset.storage.retention.ms=1234567\nconfig.storage.retention.ms=2345678\nstatus.storage.retention.ms=3456789\n")
            _, output = create(name + "-create", path, java)
            statuses(output, java, "CREATED")
            before = {}
            for kind, count, retention in [("offset", 25, "1234567"), ("config", 1, "2345678"), ("status", 5, "3456789")]:
                topic = prefix + "-" + kind
                rows = assignment(name + "-assignment-" + kind, topic)
                config = settings(name + "-config-" + kind, topic)
                assert len(rows) == count and all(len(replicas) == 1 for _, replicas in rows), rows
                assert config["cleanup.policy"] == "compact" and config["retention.ms"] == retention, config
                before[topic] = {"assignment": rows, "config": config}
            # Existing topics must not be resized or silently reconfigured.
            path = worker(name + "-existing", prefix, "offset.storage.partitions=2\nstatus.storage.partitions=2\n"
                          "offset.storage.retention.ms=9876543\n")
            _, output = create(name + "-existing", path, java)
            statuses(output, java, "EXISTS")
            if not java:
                _, table = create(name + "-table-output", path, output_format="table")
                assert "EXISTS" in table and prefix + "-offset" in table and not table.lstrip().startswith("{"), table
            for topic, previous in before.items():
                assert assignment(name + "-unchanged-assignment-" + topic, topic) == previous["assignment"]
                assert settings(name + "-unchanged-config-" + topic, topic) == previous["config"]

            existing_prefix = prefix + "-noncompact"
            existing = existing_prefix + "-offset"
            f.cli(name + "-create-noncompact", "-b", f.endpoint, "topics", "create", "--topic", existing,
                  "--partitions", "2", "--replication-factor", "1", "--config", "cleanup.policy=delete")
            create(name + "-reuse-noncompact", worker(name + "-noncompact", existing_prefix), java)
            assert len(assignment(name + "-noncompact-partitions", existing)) == 2
            assert settings(name + "-noncompact-config", existing)["cleanup.policy"] == "delete"
            print("PASS", name, "real 25/1/5 RF1 compact creation/settings; existing assignments/configs untouched", flush=True)

            for invalid_key, invalid_value in [("status.storage.topic", " "), ("status.storage.replication.factor", "32768")]:
                before_topics = topics(name + "-invalid-before")
                path = worker(name + "-invalid", prefix + "-invalid", invalid_key + "=" + invalid_value + "\n")
                code, _ = create(name + "-invalid-" + invalid_key, path, java, success=False)
                assert code != 0
                assert topics(name + "-invalid-after") == before_topics
            # The default RF=3 cannot be satisfied by this genuine one-broker
            # fixture. It must fail, never claim a successful creation.
            before_topics = topics(name + "-default-rf-before")
            path = worker(name + "-default-rf", prefix + "-default-rf", "offset.storage.replication.factor=3\n")
            path.write_text("\n".join(line for line in path.read_text().splitlines()
                                      if not line.startswith(("offset.storage.replication.factor=", "config.storage.replication.factor=", "status.storage.replication.factor="))) + "\n")
            code, _ = create(name + "-default-rf-fails", path, java, success=False)
            assert code != 0 and topics(name + "-default-rf-after") == before_topics
            # Original executes sequentially; later failure does not roll back
            # the already-created offset topic and must not create status.
            partial = prefix + "-partial"
            path = worker(name + "-partial", partial, "config.storage.replication.factor=3\n")
            code, _ = create(name + "-partial-fails", path, java, success=False)
            assert code != 0
            after = topics(name + "-partial-topics")
            assert partial + "-offset" in after and not {partial + "-config", partial + "-status"}.intersection(after)
            print("PASS", name, "invalid-config zero mutation, unsatisfied RF rejected, actual sequential partial outcome", flush=True)

        # Add a real authenticated listener to the dedicated broker. Anonymous
        # internal/admin traffic remains super-user traffic; the measured user
        # authenticates successfully but has no Create ACL.
        auth_port = f.port()
        config_path = f.root / "server.properties"
        configuration = config_path.read_text()
        controller_port = next(line.rsplit(":", 1)[1] for line in configuration.splitlines()
                               if line.startswith("controller.quorum.voters="))
        configuration += (f"listeners=PLAINTEXT://{f.endpoint},CONTROLLER://127.0.0.1:{controller_port},SASL://127.0.0.1:{auth_port}\n"
                          f"advertised.listeners=PLAINTEXT://{f.endpoint},SASL://127.0.0.1:{auth_port}\n"
                          "listener.security.protocol.map=PLAINTEXT:PLAINTEXT,CONTROLLER:PLAINTEXT,SASL:SASL_PLAINTEXT\n"
                          "sasl.enabled.mechanisms=PLAIN\n"
                          'listener.name.sasl.plain.sasl.jaas.config=org.apache.kafka.common.security.plain.PlainLoginModule required user_denied="connect-fixture-secret";\n'
                          "authorizer.class.name=org.apache.kafka.metadata.authorizer.StandardAuthorizer\n"
                          "super.users=User:ANONYMOUS\nallow.everyone.if.no.acl.found=false\n")
        f.broker.terminate()
        f.broker.wait(timeout=20)
        config_path.write_text(configuration)
        with (f.root / "authorizer-broker.log").open("wb") as log:
            f.broker = subprocess.Popen(f.java_args("kafka.Kafka", config_path), stdout=log, stderr=subprocess.STDOUT)
        for attempt in range(90):
            code, _ = f.cli(f"authorizer-ready-{attempt}", "-b", f.endpoint, "--timeout-ms", "1000", "topics", "list", success=False, timeout=10)
            if code == 0:
                break
            assert f.broker.poll() is None
            time.sleep(.2)
        else:
            raise AssertionError("authorizer broker readiness timeout")
        auth = 'security.protocol=SASL_PLAINTEXT\nsasl.mechanism=PLAIN\n'
        native_auth = auth + 'sasl.username=denied\nsasl.password=connect-fixture-secret\n'
        java_auth = auth + ('sasl.jaas.config=org.apache.kafka.common.security.plain.PlainLoginModule '
                            'required username="denied" password="connect-fixture-secret";\n')
        for java in (False, True):
            label = "denied-original" if java else "denied-native"
            before_topics = topics(label + "-before")
            # Same broker identity, client-specific public configuration. Native
            # intentionally rejects Java-only JAAS before any broker request.
            path = worker(label, label, java_auth if java else native_auth,
                          bootstrap=f"127.0.0.1:{auth_port}")
            code, output = create(label, path, java, success=False)
            assert "connect-fixture-secret" not in output
            assert topics(label + "-after") == before_topics
            if java:
                # The original TopicAdmin's legacy fallback does not prove
                # existence; retain that differential instead of copying it.
                assert code == 0 and output.count("Internal topic already exists:") == 3, (code, output)
            else:
                document = json.loads(output)
                assert code != 0 and document["errors"], (code, document)
                assert [row["status"] for row in document["data"]] == ["NOT_CREATED"] * 3, document
                assert all("existence unverified" in row["error"] for row in document["data"]), document
            print("PASS", label, "real authorization refusal leaves zero new topics; fallback result reported accurately", flush=True)


if __name__ == "__main__":
    main()
