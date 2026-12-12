#!/usr/bin/env python3
"""Real official Trogdor REST services, safe NoOp tasks, and native lifecycle."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import socket
import subprocess
import tempfile
import time
import urllib.error
import urllib.request


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True)
    parser.add_argument("--kafka-home", required=True)
    args = parser.parse_args()
    root = Path(tempfile.mkdtemp(prefix="kafka-native-trogdor-"))
    print("evidence directory:", root, flush=True)
    binary = str(Path(args.binary).resolve())
    home = Path(args.kafka_home)
    processes = []
    outcomes = {}
    passed = False

    def port():
        with socket.socket() as reserved:
            reserved.bind(("127.0.0.1", 0))
            return reserved.getsockname()[1]

    agent_port, coordinator_port = port(), port()
    endpoints = {"client": f"127.0.0.1:{coordinator_port}", "agent-client": f"127.0.0.1:{agent_port}"}

    def run(label, command, success=True, env=None):
        result = subprocess.run(list(map(str, command)), capture_output=True, text=True, timeout=20, env=env)
        assert "trogdor-fixture-secret" not in result.stdout + result.stderr, "secret emitted by client"
        (root / (label + ".stdout")).write_text(result.stdout)
        (root / (label + ".stderr")).write_text(result.stderr)
        outcomes[label] = result.returncode
        if success:
            assert result.returncode == 0, (label, result.returncode, result.stdout, result.stderr)
        return result

    def native(label, mode, action, *options, execute=False, success=True, raw=True):
        command = [binary, "--timeout-ms", "5000", "trogdor"]
        if execute:
            command += ["--execute"]
        command += [mode, action, "--target", endpoints[mode]]
        if raw:
            command += ["--json"]
        return run(label, [*command, *options], success)

    def original(label, mode, action, *options, success=True):
        klass = "org.apache.kafka.trogdor." + ("coordinator.CoordinatorClient" if mode == "client" else "agent.AgentClient")
        return run(label, ["java", "-Xmx128m", "-XX:ActiveProcessorCount=2", "-cp", str(home / "libs/*"),
                           klass, action, "--target", endpoints[mode], *options], success)

    def tasks(label):
        return json.loads(native(label, "client", "showTasks", success=False).stdout).get("tasks", {})

    def task(label, task_id):
        return json.loads(native(label, "client", "showTask", "--id", task_id).stdout)

    def workers(label):
        return json.loads(native(label, "agent-client", "status").stdout).get("workers", {})

    def until(label, predicate):
        deadline = time.monotonic() + 20
        while time.monotonic() < deadline:
            assert all(process.poll() is None for _, process, _ in processes), "owned Trogdor server stopped"
            if predicate():
                return
            time.sleep(0.1)
        raise AssertionError(label + " readiness deadline")

    try:
        config = root / "platform.json"
        config.write_text(json.dumps({"platform": "org.apache.kafka.trogdor.basic.BasicPlatform", "nodes": {
            "owned-node": {"hostname": "127.0.0.1", "trogdor.agent.port": agent_port,
                           "trogdor.coordinator.port": coordinator_port}}}))
        for mode in ["agent", "coordinator"]:
            refused = run("native-runtime-boundary-" + mode, [binary, "trogdor", mode,
                "--" + mode + ".config", config, "--node-name", "owned-node"], success=False)
            assert refused.returncode == 1 and "Java runtime" in refused.stderr
        logging = root / "log4j2.xml"
        logging.write_text('<Configuration><Appenders><Console name="console"><PatternLayout pattern="%d %p %c %m%n"/></Console></Appenders><Loggers><Root level="warn"><AppenderRef ref="console"/></Root></Loggers></Configuration>')
        for mode, klass in [("agent", "org.apache.kafka.trogdor.agent.Agent"),
                            ("coordinator", "org.apache.kafka.trogdor.coordinator.Coordinator")]:
            log = (root / (mode + ".server.log")).open("wb")
            process = subprocess.Popen(["java", "-Xms32m", "-Xmx192m", "-XX:ActiveProcessorCount=2",
                f"-Dlog4j2.configurationFile={logging}", "-cp", str(home / "libs/*"), klass,
                "--" + mode + ".config", str(config), "--node-name", "owned-node"], stdout=log, stderr=subprocess.STDOUT)
            processes.append((mode, process, log))
        (root / "binary-sha256.txt").write_text(hashlib.sha256(Path(binary).read_bytes()).hexdigest() + "\n")
        for mode in endpoints:
            until(mode, lambda: native("ready-" + mode, mode, "status", success=False).returncode == 0)
            native_status = json.loads(native("native-status-" + mode, mode, "status").stdout)
            java_status = json.loads(original("java-status-" + mode, mode, "status", "--json").stdout)
            assert native_status == java_status, (native_status, java_status)
            uptime = json.loads(native("native-uptime-" + mode, mode, "uptime").stdout)
            assert uptime["serverStartMs"] == java_status["serverStartMs"] and uptime["nowMs"] >= uptime["serverStartMs"]
        native_empty = native("native-empty", "client", "showTasks", success=False)
        java_empty = original("java-empty", "client", "showTasks", "--json", success=False)
        assert native_empty.returncode == java_empty.returncode == 1 and json.loads(native_empty.stdout) == json.loads(java_empty.stdout)
        empty_path = root / "no-helpers"
        empty_path.mkdir()
        environment = os.environ.copy()
        environment["PATH"] = str(empty_path)
        no_helpers = run("no-runtime-helpers", [binary, "trogdor", "client", "status", "--target", endpoints["client"], "--json"], env=environment)
        assert json.loads(no_helpers.stdout)["serverStartMs"] > 0
        print("PASS real status/uptime readbacks and original empty-set JSON/exit1", flush=True)

        spec = {"class": "org.apache.kafka.trogdor.task.NoOpTaskSpec", "startMs": 0, "durationMs": 60000}
        literal = json.dumps(spec)
        comments = root / "noop-with-comments.json"
        comments.write_text('{/* public Jackson-compatible comment */' + literal[1:])
        preview = native("create-preview", "client", "createTask", "--id", "preview-only", "--spec", literal)
        assert json.loads(preview.stdout)["status"] == "PREVIEW" and "preview-only" not in tasks("preview-state")
        native("create-real", "client", "createTask", "--id", "native-noop", "--spec", comments, execute=True)
        until("actual coordinator worker running", lambda: task("running-task", "native-noop")["state"] == "RUNNING"
              and any(worker["taskId"] == "native-noop" and worker["state"] == "RUNNING" for worker in workers("running-workers").values()))
        effective_spec = task("spec-readback", "native-noop")["spec"]
        assert effective_spec["class"] == spec["class"] and effective_spec["durationMs"] == spec["durationMs"]
        assert 0 < effective_spec["startMs"] <= time.time_ns() // 1_000_000
        java_task = json.loads(original("java-task", "client", "showTask", "--id", "native-noop", "--json").stdout)
        assert java_task["state"] == "RUNNING" and java_task["spec"] == effective_spec
        verbose = native("native-verbose-table", "client", "showTask", "--id", "native-noop", "--verbose", raw=False)
        assert "durationMs" in verbose.stdout and "status" in verbose.stdout
        show_status = native("native-show-status", "client", "showTask", "--id", "native-noop", "--show-status", raw=False)
        assert "status" in show_status.stdout
        envelope = run("global-json-envelope", [binary, "--output", "json", "trogdor", "client", "showTask",
                       "--target", endpoints["client"], "--id", "native-noop"])
        envelope = json.loads(envelope.stdout)
        assert envelope["command"] == "trogdor" and not envelope["errors"] and envelope["data"]["spec"] == effective_spec
        native("same-spec-idempotent", "client", "createTask", "--id", "native-noop", "--spec", literal, execute=True)
        conflict = native("conflict", "client", "createTask", "--id", "native-noop", "--spec",
                          json.dumps({**spec, "durationMs": 60001}), execute=True, success=False)
        assert conflict.returncode != 0 and "409" in conflict.stderr and "Conflict" in conflict.stderr
        original_conflict = original("java-conflict", "client", "createTask", "--id", "native-noop", "--spec",
                                     json.dumps({**spec, "durationMs": 60001}), success=False)
        assert original_conflict.returncode == 1 and "409" in original_conflict.stdout
        assert "native-noop" in json.loads(native("filter-fullmatch", "client", "showTasks", "--id-pattern", r"(?=native-)native-(noop)\1?").stdout)["tasks"]
        no_match = native("filter-empty-fullmatch", "client", "showTasks", "--id-pattern", "native", success=False)
        assert no_match.returncode == 1 and not json.loads(no_match.stdout).get("tasks")
        state = native("filter-state", "client", "showTasks", "--id", "native-noop", "--state", "RUNNING")
        assert set(json.loads(state.stdout)["tasks"]) == {"native-noop"}
        preview = native("stop-preview", "client", "stopTask", "--id", "native-noop")
        assert json.loads(preview.stdout)["status"] == "PREVIEW" and task("stop-preview-state", "native-noop")["state"] == "RUNNING"
        native("stop-real", "client", "stopTask", "--id", "native-noop", execute=True)
        until("actual task stopped", lambda: task("done-task", "native-noop")["state"] == "DONE")
        assert not task("done-no-error", "native-noop").get("error")
        native("destroy-real", "client", "destroyTask", "--id", "native-noop", execute=True)
        until("task destroyed", lambda: "native-noop" not in tasks("destroyed-tasks"))
        missing = native("unknown-task", "client", "showTask", "--id", "native-noop", success=False)
        assert missing.returncode == 1 and "HTTP 404" in missing.stderr
        print("PASS real NoOp task create/idempotence/409/filters/preview/stop/destroy/404 with Java state oracle", flush=True)

        native("create-worker-preview", "agent-client", "createWorker", "--workerId", "7", "--taskId", "native-worker", "--spec", literal)
        assert "7" not in workers("worker-preview-state")
        worker_spec = {**spec, "startMs": time.time_ns() // 1_000_000}
        native("create-worker", "agent-client", "createWorker", "--workerId", "7", "--taskId", "native-worker", "--spec", json.dumps(worker_spec), execute=True)
        until("actual worker running", lambda: (worker := workers("worker-running").get("7", {})).get("state") == "RUNNING"
              and worker.get("status") == "active")
        java_workers = json.loads(original("java-worker-state", "agent-client", "status", "--json").stdout)["workers"]
        assert java_workers["7"]["taskId"] == "native-worker" and java_workers["7"]["spec"] == worker_spec
        native("stop-worker", "agent-client", "stopWorker", "--workerId", "7", execute=True)
        until("actual worker done", lambda: workers("worker-done").get("7", {}).get("state") == "DONE")
        assert workers("worker-stopped-no-error")["7"]["status"] == "done" and not workers("worker-stop-error")["7"].get("error")
        native("destroy-worker", "agent-client", "destroyWorker", "--workerId", "7", execute=True)
        until("worker removed", lambda: "7" not in workers("worker-removed"))
        broken = original("java-worker-id-parser", "agent-client", "stopWorker", "--workerId", "7", success=False)
        assert broken.returncode != 0 and "unrecognized arguments" in broken.stderr
        expired = {**spec, "startMs": 0, "durationMs": 1}
        native("create-expired-noop", "agent-client", "createWorker", "--workerId", "8", "--taskId", "expired-noop", "--spec", json.dumps(expired), execute=True)
        until("actual terminal worker failure", lambda: (worker := workers("expired-worker-readback").get("8", {})).get("state") == "DONE"
              and worker.get("error") == "worker expired")
        java_expired = json.loads(original("java-expired-worker", "agent-client", "status", "--json").stdout)["workers"]["8"]
        assert java_expired["state"] == "DONE" and java_expired["error"] == "worker expired"
        native("destroy-expired-worker", "agent-client", "destroyWorker", "--workerId", "8", execute=True)
        until("failed worker removed", lambda: "8" not in workers("failed-worker-removed"))
        print("PASS valid native i64 worker CRUD, independent Java status; actual original workerId CLI parser bug recorded", flush=True)

        invalid_spec = {**spec, "class": "org.apache.kafka.trogdor.task.DoesNotExist", "secret": "trogdor-fixture-secret"}
        malformed = native("server-class-refusal", "client", "createTask", "--id", "bad-class", "--spec",
                           json.dumps(invalid_spec),
                           execute=True, success=False)
        assert malformed.returncode != 0 and "HTTP 501" in malformed.stderr
        oracle_request = urllib.request.Request("http://" + endpoints["client"] + "/coordinator/task/create",
            data=json.dumps({"id": "bad-class", "spec": invalid_spec}).encode(), headers={"Content-Type": "application/json"})
        try:
            urllib.request.urlopen(oracle_request, timeout=5)
            raise AssertionError("independent HTTP oracle unexpectedly accepted nonexistent class")
        except urllib.error.HTTPError as error:
            assert error.code == 501
            outcomes["independent-http-class-refusal"] = error.code
            error.close()
        assert "bad-class" not in tasks("failed-create-no-task")
        alias = root / "trogdor.sh"
        alias.symlink_to(binary)
        run("alias-create", [alias, "client", "createTask", "--target", endpoints["client"], "--id", "alias-noop", "--spec", literal])
        until("alias really executes", lambda: "alias-noop" in tasks("alias-readback"))
        native("alias-stop", "client", "stopTask", "--id", "alias-noop", execute=True)
        until("alias task done", lambda: task("alias-done", "alias-noop")["state"] == "DONE")
        native("alias-destroy", "client", "destroyTask", "--id", "alias-noop", execute=True)
        preview = native("shutdown-preview", "client", "shutdown")
        assert json.loads(preview.stdout)["status"] == "PREVIEW"
        native("shutdown-preview-still-running", "client", "status")
        native("shutdown-coordinator", "client", "shutdown", execute=True)
        processes[1][1].wait(timeout=15)
        native("agent-independent-after-coordinator-shutdown", "agent-client", "status")
        native("shutdown-agent", "agent-client", "shutdown", execute=True)
        processes[0][1].wait(timeout=15)
        print("PASS actual server failure, compatibility alias execution and safe preview/real shutdown", flush=True)
        passed = True
    finally:
        cleanup = []
        for name, process, log in reversed(processes):
            forced = False
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=15)
                except subprocess.TimeoutExpired:
                    forced = True
                    process.kill()
                    process.wait()
            log.close()
            cleanup.append({"server": name, "pid": process.pid, "exit_code": process.returncode, "forced": forced})
        (root / "outcomes.json").write_text(json.dumps(outcomes, indent=2))
        (root / "cleanup.json").write_text(json.dumps({"passed": passed, "processes": cleanup}))
        assert all(not row["forced"] for row in cleanup)


if __name__ == "__main__":
    main()
