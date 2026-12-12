#!/usr/bin/env python3
"""Real transaction recovery; Rust CLI creates records and performs every action."""
import argparse
import json
import os
from pathlib import Path
import socket
import socketserver
import struct
import subprocess
import tempfile
import threading
import time


def free_port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


def exact(sock, size):
    data = bytearray()
    while len(data) < size:
        chunk = sock.recv(size - len(data))
        if not chunk:
            raise EOFError()
        data.extend(chunk)
    return data


class FaultProxy(socketserver.ThreadingTCPServer):
    daemon_threads = True


class Forward(socketserver.BaseRequestHandler):
    def handle(self):
        try:
            with socket.create_connection(self.server.target, timeout=15) as upstream:
                while True:
                    frame = exact(self.request, 4)
                    body = exact(self.request, struct.unpack(">i", frame)[0])
                    key = struct.unpack_from(">h", body)[0]
                    if key == self.server.drop:
                        self.server.hits.append(key)
                        return  # Real TCP failure, never a fabricated API result.
                    upstream.sendall(frame + body)
                    response = exact(upstream, struct.unpack(">i", exact(upstream, 4))[0])
                    self.request.sendall(struct.pack(">i", len(response)) + response)
        except (EOFError, OSError):
            pass


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True, type=Path)
    args = parser.parse_args()
    binary = args.binary.resolve()
    broker_port, controller_port = free_port(), free_port()
    proxy = FaultProxy(("127.0.0.1", 0), Forward)
    proxy.target = ("127.0.0.1", broker_port)
    proxy.drop, proxy.hits = None, []
    threading.Thread(target=proxy.serve_forever, daemon=True).start()
    bootstrap = f"127.0.0.1:{proxy.server_address[1]}"
    container = f"kafka-transactions-recovery-{os.getpid()}"
    producers = []
    with tempfile.TemporaryDirectory(prefix="kafka-transactions-recovery-") as directory:
        root = Path(directory)
        (root / "server.properties").write_text(f"""process.roles=broker,controller
node.id=1
controller.listener.names=CONTROLLER
controller.quorum.bootstrap.servers=127.0.0.1:{controller_port}
listeners=BROKER://127.0.0.1:{broker_port},CONTROLLER://127.0.0.1:{controller_port}
advertised.listeners=BROKER://{bootstrap}
listener.security.protocol.map=BROKER:PLAINTEXT,CONTROLLER:PLAINTEXT
inter.broker.listener.name=BROKER
log.dirs=/tmp/kafka-data
offsets.topic.replication.factor=1
transaction.state.log.replication.factor=1
transaction.state.log.min.isr=1
transaction.state.log.num.partitions=1
transaction.max.timeout.ms=3600000
group.initial.rebalance.delay.ms=0
""")
        root.chmod(0o755)
        (root / "server.properties").chmod(0o644)

        def docker(*command, **kwargs):
            return subprocess.run(["docker", *command], check=True, text=True, **kwargs)

        def cli(command, data=None, success=True):
            result = subprocess.run([binary, "--bootstrap-server", bootstrap, "--timeout-ms", "10000", "--output", "json", *command], input=data, capture_output=True, text=True, timeout=30)
            assert (result.returncode == 0) == success, (command, result.stdout, result.stderr)
            return result

        def query(command):
            return json.loads(cli(command).stdout)["data"]

        def eventually(check, label):
            last = None
            for _ in range(90):
                running = subprocess.run(["docker", "inspect", "--format", "{{.State.Running}}", container], capture_output=True, text=True)
                if running.stdout.strip() != "true":
                    logs = subprocess.run(["docker", "logs", "--tail", "40", container], capture_output=True, text=True)
                    raise RuntimeError(f"fixture broker exited: {logs.stdout}{logs.stderr}")
                try:
                    value = check()
                    if value:
                        return value
                except (AssertionError, subprocess.TimeoutExpired) as error:
                    last = str(error)
                time.sleep(.25)
            raise AssertionError((label, last))

        def producer_states(topic):
            return query(["transactions", "describe-producers", "--topic", topic, "--partition", "0"])

        def open_transaction(topic, transaction_id):
            cli(["topics", "create", "--topic", topic, "--partitions", "1"])
            cli(["produce", "--topic", topic, "--sync"], "before\n")
            payload = root / f"{transaction_id}.payload"
            payload.write_text(f"uncommitted-{transaction_id}\n")
            log = (root / f"{transaction_id}.log").open("w+")
            process = subprocess.Popen([binary, "--bootstrap-server", bootstrap,
                "producer-perf-test", "--topic", topic, "--num-records", "1000000",
                "--payload-file", payload, "--throughput", "2",
                "--transactional-id", transaction_id, "--transaction-duration-ms", "3600000",
                "--command-property", "transaction.timeout.ms=3600000"], stdout=log, stderr=log, text=True)
            producers.append((process, log))
            state = eventually(lambda: next((p for p in producer_states(topic) if p["current_transaction_start_offset"] is not None), None), "open producer state")
            description = query(["transactions", "describe", "--transactional-id", transaction_id])
            assert description["transaction_state"] == "Ongoing", description
            cli(["produce", "--topic", topic, "--sync"], "after\n")
            assert values(topic, "read_committed") == ["before"]
            assert f"uncommitted-{transaction_id}" in values(topic, "read_uncommitted")
            return process, state, description

        def values(topic, isolation):
            maximum = "3" if isolation == "read_uncommitted" else "1000"
            result = cli(["consume", "--topic", topic, "--partition", "0", "--offset", "earliest", "--timeout-ms", "1000", "--max-messages", maximum, "--isolation-level", isolation, "--json"])
            return [json.loads(line)["value"] for line in result.stdout.splitlines() if line.strip()]

        def stop(process):
            if process.poll() is None:
                process.kill()
                process.wait(timeout=10)

        def oracle(*command):
            return docker("exec", container, "/opt/kafka/bin/kafka-transactions.sh", "--bootstrap-server", bootstrap, *command, capture_output=True).stdout

        docker("run", "-d", "--name", container, "--network", "host", "-e", "KAFKA_HEAP_OPTS=-Xms128m -Xmx256m", "-v", f"{root}:/fixture:ro", "--entrypoint", "/bin/bash", "apache/kafka:4.3.1", "-ec", "/opt/kafka/bin/kafka-storage.sh format -t MkU3OEVBNTcwNTJENDM2Qk -c /fixture/server.properties --ignore-formatted --standalone; exec /opt/kafka/bin/kafka-server-start.sh /fixture/server.properties", stdout=subprocess.DEVNULL)
        try:
            eventually(lambda: cli(["topics", "list"]).returncode == 0, "broker ready")
            process, state, description = open_transaction("txn-abort", "native-abort")
            assert "Ongoing" in oracle("describe", "--transactional-id", "native-abort")
            stop(process)
            cli(["transactions", "abort", "--topic", "txn-abort", "--partition", "0", "--start-offset", "999999"], success=False)
            assert any(p["current_transaction_start_offset"] == state["current_transaction_start_offset"] for p in producer_states("txn-abort"))
            cli(["transactions", "abort", "--topic", "txn-abort", "--partition", "0", "--start-offset", str(state["current_transaction_start_offset"])])
            eventually(lambda: values("txn-abort", "read_committed") == ["before", "after"], "abort advances LSO")
            assert "uncommitted-native-abort" in values("txn-abort", "read_uncommitted")
            print("PASS real abort marker: wrong start offset zero effect, actual start offset clears open state and read_committed advances without aborted records", flush=True)

            process, state, description = open_transaction("txn-fence", "native-fence")
            cli(["transactions", "forceTerminateTransaction", "--transactionalId", "native-fence"])
            eventually(lambda: process.poll() is not None, "old producer fenced")
            assert process.returncode != 0
            producer_log = next(log for candidate, log in producers if candidate is process)
            producer_log.seek(0)
            assert "fenc" in producer_log.read().lower(), "old producer must report actual fencing"
            fenced = query(["transactions", "describe", "--transactional-id", "native-fence"])
            assert fenced["producer_epoch"] > description["producer_epoch"] or fenced["producer_id"] != description["producer_id"]
            assert fenced["transaction_state"] in ("Empty", "CompleteAbort"), fenced
            assert "Ongoing" not in oracle("describe", "--transactional-id", "native-fence")
            eventually(lambda: values("txn-fence", "read_committed") == ["before", "after"], "fencing abort advances LSO")
            assert "uncommitted-native-fence" in values("txn-fence", "read_uncommitted")
            print("PASS real forceTerminateTransaction fences live Rust CLI producer, aborts transaction and restores read_committed visibility", flush=True)

            process, state, description = open_transaction("txn-hanging", "native-hanging")
            stop(process)
            assert query(["transactions", "find-hanging", "--topic", "txn-hanging", "--partition", "0", "--max-transaction-timeout", "0"]) == [], "coordinator-owned open transaction is not hanging"
            for key in (66, 65):
                proxy.drop = key
                proxy.hits.clear()
                failed = cli(["transactions", "find-hanging", "--topic", "txn-hanging", "--partition", "0", "--max-transaction-timeout", "0"], success=False)
                assert proxy.hits and not failed.stdout.strip(), (key, proxy.hits, failed.stdout)
                proxy.drop = None
                assert query(["transactions", "find-hanging", "--topic", "txn-hanging", "--partition", "0", "--max-transaction-timeout", "0"]) == []
            print("PASS ListTransactions/DescribeTransactions TCP failures cannot turn a coordinator-owned transaction into a fake orphan", flush=True)
            # Internal transaction-state deletion is forbidden by the broker.
            # Like the original Java tool, the CLI can exit zero for per-row
            # errors. Inspect the actual row rather than trusting process exit.
            offsets = query(["offsets", "--topic", "__transaction_state", "--time", "latest"])
            deletion = root / "delete-state.json"
            deletion.write_text(json.dumps({"partitions": [{"topic": row["topic"], "partition": row["partition"], "offset": row["offset"]} for row in offsets]}))
            rejected = cli(["delete-records", "--offset-json-file", str(deletion), "--execute"])
            assert any(row["error"] for row in json.loads(rejected.stdout)["data"])
            assert query(["transactions", "find-hanging", "--topic", "txn-hanging", "--partition", "0", "--max-transaction-timeout", "0"]) == []
            # Fault injection is confined to this disposable container: move
            # ONLY its coordinator log outside log.dirs, then crash/restart.
            # Neither the data topic nor KRaft metadata directory is changed.
            docker("exec", container, "/bin/mv", "/tmp/kafka-data/__transaction_state-0", "/tmp/quarantined-transaction-state")
            docker("kill", "--signal", "KILL", container, stdout=subprocess.DEVNULL)
            docker("start", container, stdout=subprocess.DEVNULL)
            eventually(lambda: cli(["topics", "list"]).returncode == 0, "restarted broker")
            hanging = eventually(lambda: query(["transactions", "find-hanging", "--topic", "txn-hanging", "--partition", "0", "--max-transaction-timeout", "0"]), "real orphan detected")
            row = next(row for row in hanging if row["producer_id"] == state["producer_id"])
            assert row["start_offset"] == state["current_transaction_start_offset"]
            java = oracle("find-hanging", "--topic", "txn-hanging", "--partition", "0", "--max-transaction-timeout", "0")
            assert "txn-hanging" in java and str(row["producer_id"]) in java, (java, row, query(["transactions", "list"]), oracle("describe", "--transactional-id", "native-hanging"))
            assert values("txn-hanging", "read_committed") == ["before"]
            cli(["transactions", "abort", "--topic", "txn-hanging", "--partition", "0", "--producer-id", str(row["producer_id"]), "--producer-epoch", str(row["producer_epoch"]), f'--coordinator-epoch={row["coordinator_epoch"]}'])
            eventually(lambda: values("txn-hanging", "read_committed") == ["before", "after"], "orphan abort advances LSO")
            assert query(["transactions", "find-hanging", "--topic", "txn-hanging", "--partition", "0", "--max-transaction-timeout", "0"]) == []
            assert "uncommitted-native-hanging" in values("txn-hanging", "read_uncommitted")
            proxy.drop = 66
            proxy.hits.clear()
            assert query(["transactions", "find-hanging", "--topic", "txn-hanging", "--partition", "0", "--max-transaction-timeout", "0"]) == []
            assert not proxy.hits, "no candidates must not require coordinator RPCs"
            proxy.drop = None
            print("PASS actual orphan survives coordinator state loss; Rust and Java find-hanging agree; explicit producer abort clears orphan and advances read_committed", flush=True)
        finally:
            for process, log in producers:
                stop(process)
                log.close()
            docker("rm", "-f", "-v", container, stdout=subprocess.DEVNULL)
            proxy.shutdown()
            proxy.server_close()


if __name__ == "__main__":
    main()
