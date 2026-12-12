#!/usr/bin/env python3
"""One management call survives actual coordinator loss within one deadline."""
import argparse
import json
import subprocess
import time

from native_group_cluster import GroupCluster


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True)
    parser.add_argument("--kafka-home", required=True)
    args = parser.parse_args()
    with GroupCluster(args.binary, args.kafka_home, 3) as fixture:
        topic, group = "native-fault-topic-coordinator", "native-fault-group-coordinator"
        fixture.rows("create", "topics", "create", "--topic", topic, "--partitions", "1", "--replication-factor", "3")
        fixture.native("produce", "produce", "--topic", topic, "--sync", data="".join(f"coordinator-{i}\n" for i in range(5)))
        fixture.native("seed", "consume", "--topic", topic, "--group", group, "--max-messages", "5", "--from-beginning",
                       "--command-property", "group.protocol=classic")

        def offsets(label):
            return {(row["topic"], row["partition"]): row["committed_offset"]
                    for row in fixture.rows(label, "groups", "describe", "--group", group)}

        fixture.until("real committed seed", lambda: offsets("seed-readback") == {(topic, 0): 5})
        fixture.until("offsets RF3 ISR3", lambda: len(replicas := fixture.rows(
            "offsets-replicas", "topics", "describe", "--topic", "__consumer_offsets")) == 1
            and all(len(row["replicas"]) == 3 and len(row["isr"]) == 3 for row in replicas))
        before = fixture.rows("before-coordinator", "groups", "describe", "--group", group, "--state", restricted=True)[0]
        old = before["coordinator_id"]
        gate = fixture.proxies[old]
        gate.armed = True
        budget_ms = 15000
        command = [fixture.binary, "-b", fixture.endpoint, "--command-config", fixture.bob,
                   "--timeout-ms", str(budget_ms), "--output", "json", "groups", "delete-offsets",
                   "--group", group, "--topic", topic + ":0", "--execute"]
        started = time.monotonic()
        client = subprocess.Popen(list(map(str, command)), stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
        try:
            assert gate.hit.wait(8), "single native mutation did not reach actual old coordinator"
            process = fixture.processes[old]
            process.kill()  # Intentional, precisely owned coordinator-loss injection.
            fixture.faulted.add(process.pid)
            process.wait(timeout=3)
            gate.release.set()
            remaining = budget_ms / 1000 - (time.monotonic() - started)
            assert remaining > 0, "fault setup exhausted the original command deadline"
            stdout, stderr = client.communicate(timeout=remaining)
        finally:
            gate.release.set()
            if client.poll() is None:
                client.kill()
                client.wait()
        elapsed = time.monotonic() - started
        assert "group-fixture-secret" not in stdout + stderr
        (fixture.root / "single-mutation.stdout").write_text(stdout)
        (fixture.root / "single-mutation.stderr").write_text(stderr)
        (fixture.root / "single-mutation-timing.json").write_text(json.dumps({
            "budget_ms": budget_ms, "elapsed_ms": elapsed * 1000, "exit_code": client.returncode,
            "old_coordinator": old, "single_cli_invocation": True, "first_request_forwarded": False,
        }))
        assert client.returncode == 0 and elapsed <= budget_ms / 1000, (client.returncode, elapsed, stdout, stderr)
        document = json.loads(stdout)
        assert not document["errors"] and len(document["data"]) == 1 and document["data"][0]["status"] == "DELETED", document
        after = fixture.rows("new-coordinator", "groups", "describe", "--group", group, "--state", restricted=True)[0]
        assert after["coordinator_id"] != old, (before, after)
        assert offsets("mutation-final-readback") == {}
        observed = [request for proxy in fixture.proxies.values() for request in proxy.requests if request["api_key"] == 47]
        assert any(request["node"] == old for request in observed) and any(request["node"] == after["coordinator_id"] for request in observed), observed
        fixture.start_node(old)
        fixture.until("old node rejoins offsets ISR", lambda: len(replicas := fixture.rows(
            "recovered-offsets-isr", "topics", "describe", "--topic", "__consumer_offsets")) == 1
            and all(len(row["isr"]) == 3 for row in replicas))
        assert offsets("recovered-offset-durability") == {}
        (fixture.root / "coordinator-evidence.json").write_text(json.dumps({"before": before, "after": after,
                                                                          "offset_delete_requests": observed}, indent=2))
        print("PASS actual coordinator loss: one native mutation, same total deadline, new owner and durable exact final state", flush=True)
        # Separate bounded tail: every mutation frame fails before forwarding.
        # This proves retry exhaustion fails, never mutates or loops forever.
        fixture.rows("restore-budget-control", "groups", "reset-offsets", "--group", group, "--topic", topic + ":0",
                     "--to-offset", "5", "--execute")
        assert offsets("budget-control-baseline") == {(topic, 0): 5}
        for proxy in fixture.proxies.values():
            proxy.drop_offset_deletes = True
        started = time.monotonic()
        try:
            refused = fixture.invoke("budget-exhaustion", [fixture.binary, "-b", fixture.endpoint,
                "--command-config", fixture.bob, "--timeout-ms", "1500", "--output", "json", "groups",
                "delete-offsets", "--group", group, "--topic", topic + ":0", "--execute"], success=False, timeout=4)
        finally:
            for proxy in fixture.proxies.values():
                proxy.drop_offset_deletes = False
        elapsed = time.monotonic() - started
        assert refused.returncode != 0 and any(word in refused.stderr.lower() for word in ["deadline", "timed out"]), refused.stderr
        assert offsets("budget-exhaustion-zero-side-effects") == {(topic, 0): 5}
        dropped = [request for proxy in fixture.proxies.values() for request in proxy.requests if "injection" in request]
        assert len(dropped) > 1, "budget control did not actually retry"
        (fixture.root / "budget-evidence.json").write_text(json.dumps({
            "ffi_budget_ms": 1500, "cli_wall_ms_including_metadata_and_teardown": elapsed * 1000,
            "outer_deadline_ms": 4000, "exit_code": refused.returncode, "unforwarded_attempts": len(dropped),
            "baseline_offset": 5, "final_offset": 5,
        }))
        print("PASS typed transport retries exhaust one request budget with explicit failure and zero mutation", flush=True)


if __name__ == "__main__":
    main()
