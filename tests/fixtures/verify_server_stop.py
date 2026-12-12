#!/usr/bin/env python3
"""Only signal the exact broker PID owned by this fixture; never scan-and-kill peers."""
import argparse
import json
import os
from pathlib import Path
import subprocess
import time

from native_broker_fixture import BrokerFixture


def main(args):
    with BrokerFixture(args.binary, args.kafka_home, keep=True) as fixture:
        def native(label, *options, success=True, alias=None):
            command = [alias] if alias else [fixture.binary, "server-stop"]
            result = subprocess.run([*map(str, command), "--output", "json", *map(str, options)],
                                    capture_output=True, timeout=10, env=dict(os.environ, PATH=""))
            (fixture.root / (label + ".stdout")).write_bytes(result.stdout)
            (fixture.root / (label + ".stderr")).write_bytes(result.stderr)
            assert (result.returncode == 0) == success, (label, result.returncode, result.stderr)
            return json.loads(result.stdout) if result.stdout else None

        def restart():
            with (fixture.root / "broker.log").open("ab") as log:
                fixture.broker = subprocess.Popen(fixture.java_args("kafka.Kafka", fixture.root / "server.properties"),
                                                stdout=log, stderr=subprocess.STDOUT)
            deadline = time.monotonic() + 30
            while time.monotonic() < deadline:
                code, _ = fixture.cli("restart-ready", "-b", fixture.endpoint, "--timeout-ms", "500",
                                      "topics", "list", success=False)
                if code == 0:
                    return
                assert fixture.broker.poll() is None
                time.sleep(.1)
            raise AssertionError("owned broker restart deadline")

        fixture.cli("create-proof", "-b", fixture.endpoint, "topics", "create", "--topic", "stop-proof",
                    "--partitions", "1", "--replication-factor", "1")
        pid = fixture.broker.pid
        preview = native("preview", "--pid", pid, "--node-id", "1", "--process-role", "wrong")
        assert preview["data"] == [{"pid": pid, "signal": 15, "status": "PREVIEW", "error": None}]
        assert fixture.broker.poll() is None
        native("wrong-node", "--pid", pid, "--node-id", "999", "--execute", success=False)
        native("wrong-role", "--pid", pid, "--process-role", "broker", "--execute", success=False)
        role = native("exact-role", "--pid", pid, "--process-role", "broker,controller")
        assert role["data"][0]["pid"] == pid and fixture.broker.poll() is None
        native("not-java", "--pid", os.getpid(), "--execute", success=False)
        native("invalid-signal", "--pid", pid, "--signal", "TERM;invalid", "--execute", success=False)
        assert fixture.broker.poll() is None
        probe = native("signal-zero", "--pid", pid, "--signal", "0", "--execute")
        assert probe["data"][0]["status"] == "SIGNALLED" and fixture.broker.poll() is None
        stopped = native("native-term", "--pid", pid, "--execute")
        assert stopped["data"][0]["status"] == "SIGNALLED"
        fixture.broker.wait(timeout=20)
        restart()
        alias = fixture.root / "kafka-server-stop.sh"
        alias.symlink_to(fixture.binary)
        stopped = native("alias-term", "--pid", fixture.broker.pid, alias=alias)
        assert stopped["data"][0]["status"] == "SIGNALLED"
        fixture.broker.wait(timeout=20)
        restart()

        # Restrict the *official shell oracle's* ps view to one real owned PID.
        # kill still targets that actual broker; no status or signal is mocked.
        helpers = fixture.root / "oracle-bin"
        helpers.mkdir()
        ps = helpers / "ps"
        ps.write_text('#!/bin/sh\nexec /bin/ps -p "$ORACLE_KAFKA_PID" -o pid=,args=\n')
        ps.chmod(0o700)
        env = dict(os.environ, PATH=str(helpers) + os.pathsep + os.environ.get("PATH", ""),
                   ORACLE_KAFKA_PID=str(fixture.broker.pid), SIGNAL="TERM")
        result = subprocess.run(["bash", str(Path(args.kafka_home) / "bin/kafka-server-stop.sh"), "--node-id=1"],
                                capture_output=True, env=env, timeout=15)
        (fixture.root / "official.stdout").write_bytes(result.stdout)
        (fixture.root / "official.stderr").write_bytes(result.stderr)
        assert result.returncode == 0, result.stderr
        fixture.broker.wait(timeout=20)
        (fixture.root / "proof.json").write_text(json.dumps({"native": "actual TERM", "alias": "actual TERM",
            "official": "actual TERM with owned-PID ps restriction", "empty_path_native": True,
            "selection_preview_and_rejection": True}))
        print("PASS owned actual broker selection, previews, invalid input, signal0 and three real stops", flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True)
    parser.add_argument("--kafka-home", required=True)
    main(parser.parse_args())
