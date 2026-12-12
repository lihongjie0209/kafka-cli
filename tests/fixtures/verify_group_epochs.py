#!/usr/bin/env python3
"""Real KIP-848 native 1->2->1 membership, commits and epoch convergence."""
import argparse
import json
import signal
import subprocess

from native_group_cluster import GroupCluster


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True)
    parser.add_argument("--kafka-home", required=True)
    args = parser.parse_args()
    with GroupCluster(args.binary, args.kafka_home, 1) as fixture:
        topic, group = "native-fault-topic-epochs", "native-fault-group-epochs"
        children = []
        expected = set()
        snapshots = []
        fixture.rows("create", "topics", "create", "--topic", topic, "--partitions", "4", "--replication-factor", "1")

        def produce(label, start, count):
            records = [{"partition": partition, "value": f"epoch-{partition}-{offset}"}
                       for partition in range(4) for offset in range(start, start + count)]
            expected.update(record["value"] for record in records)
            fixture.native(label, "produce", "--topic", topic, "--json", "--sync",
                           data="".join(json.dumps(record) + "\n" for record in records))

        def start(label):
            path = fixture.root / (label + ".stdout")
            output = path.open("wb")
            error = (fixture.root / (label + ".stderr")).open("wb")
            command = [fixture.binary, "-b", fixture.endpoint, "--command-config", fixture.bob,
                       "consume", "--topic", topic, "--group", group, "--from-beginning", "--json",
                       "--command-property", "group.protocol=consumer", "--command-property", "auto.commit.interval.ms=500",
                       "--command-property", "client.id=" + label]
            process = subprocess.Popen(list(map(str, command)), stdout=output, stderr=error)
            child = {"process": process, "output": output, "error": error, "path": path, "label": label}
            children.append(child)
            return child

        def stop(child):
            process = child["process"]
            if process.poll() is None:
                process.send_signal(signal.SIGINT)
                assert process.wait(timeout=15) == 0, (child["label"], process.returncode)
            child["output"].close()
            child["error"].close()

        def observed():
            values = set()
            for child in children:
                text = child["path"].read_text()
                lines = text.splitlines()
                if text and not text.endswith("\n"):
                    lines = lines[:-1]
                for line in lines:
                    row = json.loads(line)
                    assert row["topic"] == topic and 0 <= row["partition"] < 4
                    assert row["value"] == f'epoch-{row["partition"]}-{row["offset"]}', row
                    values.add(row["value"])
            assert values.issubset(expected), (values, expected)
            return values

        def offsets(label):
            return fixture.rows(label, "groups", "describe", "--group", group)

        def committed(label, offset):
            rows = offsets(label)
            return len(rows) == 4 and all(row["committed_offset"] == offset and row["lag"] == 0 for row in rows)

        def snapshot(label, count):
            for child in children:
                if not child["output"].closed:
                    assert child["process"].poll() is None, (child["label"], "consumer exited")
            state = fixture.rows(label + "-state", "--verbose", "groups", "describe", "--group", group,
                                 "--state", restricted=True)[0]
            members = fixture.rows(label + "-members", "--verbose", "groups", "describe", "--group", group,
                                   "--members", restricted=True)
            if state["state"] != "Stable" or state["members"] != count or len(members) != count:
                return False
            epoch, target = state["group_epoch"], state["target_assignment_epoch"]
            if epoch is None or target is None or epoch != target or epoch <= 0:
                return False
            assignments = []
            for member in members:
                if member["current_epoch"] != target or member["target_epoch"] != target:
                    return False
                if member["assignment"] != member["target_assignment"]:
                    return False
                partitions = member["assignment"].split(",") if member["assignment"] else []
                assignments.extend(partitions)
            assert len(assignments) == 4 and set(assignments) == {f"{topic}:{p}" for p in range(4)}, assignments
            return {"label": label, "state": state, "members": members}

        def official(snapshot):
            label = snapshot["label"]
            state = fixture.invoke(label + "-java-state", fixture.java_args(
                "org.apache.kafka.tools.consumer.group.ConsumerGroupCommand", "--bootstrap-server", fixture.endpoint,
                "--command-config", fixture.java_bob, "--describe", "--group", group, "--state", "--verbose"))
            data = next(line.split() for line in state.stdout.splitlines() if line.startswith(group + " "))
            assert list(map(int, data[-3:])) == [snapshot["state"]["group_epoch"],
                                               snapshot["state"]["target_assignment_epoch"], len(snapshot["members"])], data
            actual = fixture.invoke(label + "-java-members", fixture.java_args(
                "org.apache.kafka.tools.consumer.group.ConsumerGroupCommand", "--bootstrap-server", fixture.endpoint,
                "--command-config", fixture.java_bob, "--describe", "--group", group, "--members", "--verbose"))
            lines = [line.split() for line in actual.stdout.splitlines() if line.startswith(group + " ")]
            indexed = {line[1]: line for line in lines}
            assert set(indexed) == {member["member_id"] for member in snapshot["members"]}, indexed
            for member in snapshot["members"]:
                line = indexed[member["member_id"]]
                assert int(line[5]) == member["current_epoch"] and int(line[7]) == member["target_epoch"], line

        try:
            produce("phase-one-produce", 0, 8)
            first = start("native-epoch-first")
            one = fixture.until("one real consumer stable", lambda: snapshot("one", 1))
            fixture.until("first actual commits", lambda: committed("first-commits", 8))
            fixture.until("first records delivered", lambda: observed() == expected)
            official(one)
            snapshots.append(one)
            second = start("native-epoch-second")
            two = fixture.until("two real consumers stable", lambda: snapshot("two", 2))
            assert two["state"]["group_epoch"] > one["state"]["group_epoch"]
            official(two)
            snapshots.append(two)
            produce("phase-two-produce", 8, 8)
            fixture.until("two members actual commits", lambda: committed("two-commits", 16))
            fixture.until("all records across two consumers", lambda: observed() == expected)
            # Both current owners must actually receive post-rebalance data.
            for child in [first, second]:
                assert any(json.loads(line)["offset"] >= 8 for line in child["path"].read_text().splitlines())
            stop(second)
            restored = fixture.until("one remaining consumer stable", lambda: snapshot("restored", 1))
            assert restored["state"]["group_epoch"] > two["state"]["group_epoch"]
            official(restored)
            snapshots.append(restored)
            produce("phase-three-produce", 16, 1)
            fixture.until("remaining member commits all partitions", lambda: committed("final-commits", 17))
            fixture.until("full actual delivery coverage", lambda: observed() == expected)
            stop(first)
            fixture.until("group empty after owned consumers stop", lambda: len(state := fixture.rows(
                "empty-state", "groups", "describe", "--group", group, "--state")) == 1
                and state[0]["state"] == "Empty" and state[0]["members"] == 0)
            (fixture.root / "epoch-evidence.json").write_text(json.dumps({"snapshots": snapshots,
                "expected_unique_records": len(expected), "observed_unique_records": len(observed()),
                "duplicates_allowed": True, "final_offsets": offsets("final-offset-readback")}, indent=2))
            print("PASS actual KIP848 1->2->1 epochs/target convergence, disjoint complete assignments, Java equality and 68 committed records", flush=True)
        finally:
            cleanup = []
            for child in children:
                process = child["process"]
                forced = process.poll() is None and not child["output"].closed
                if process.poll() is None:
                    process.kill()
                    process.wait()
                child["output"].close()
                child["error"].close()
                cleanup.append({"pid": process.pid, "exit_code": process.returncode, "forced": forced})
            (fixture.root / "consumer-cleanup.json").write_text(json.dumps(cleanup))


if __name__ == "__main__":
    main()
