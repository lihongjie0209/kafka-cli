#!/usr/bin/env python3
"""Real short DGC lease, slow getters, JRMP evidence and SIGINT cleanup."""
import argparse
import hashlib
import json
from pathlib import Path
import selectors
import signal
import socket
import subprocess
import tempfile
import threading
import time


class Proxy:
    def __init__(self, port):
        self.listener = socket.socket()
        self.listener.bind(("127.0.0.2", port))
        self.listener.listen()
        self.listener.settimeout(0.2)
        self.port = port
        self.stopped = threading.Event()
        self.requests = []
        self.workers = []
        self.worker = threading.Thread(target=self.accept)
        self.worker.start()

    def accept(self):
        while not self.stopped.is_set():
            try:
                client, _ = self.listener.accept()
            except socket.timeout:
                continue
            worker = threading.Thread(target=self.forward, args=(client,))
            worker.start()
            self.workers.append(worker)

    def forward(self, client):
        captured = bytearray()
        with client, socket.create_connection(("127.0.0.1", self.port), timeout=10) as backend:
            client.settimeout(10)

            def copy(source, destination, record):
                try:
                    while data := source.recv(65536):
                        if record:
                            captured.extend(data)
                        destination.sendall(data)
                except (OSError, TimeoutError):
                    pass
                finally:
                    try:
                        destination.shutdown(socket.SHUT_WR)
                    except OSError:
                        pass

            reverse = threading.Thread(target=copy, args=(backend, client, False))
            reverse.start()
            copy(client, backend, True)
            reverse.join()
        data = bytes(captured)
        if data[:8] == b"JRMI\x00\x02\x4c\x54":
            self.requests.append({"kind": "ack", "bytes": len(data)})
        elif data[:14] == b"JRMI\x00\x02\x4c\x50\xac\xed\x00\x05\x77\x22" and len(data) >= 48:
            self.requests.append({"kind": "call", "object": int.from_bytes(data[14:22], "big", signed=True),
                                  "operation": int.from_bytes(data[36:40], "big", signed=True), "bytes": len(data)})

    def close(self):
        self.stopped.set()
        self.worker.join(timeout=5)
        self.listener.close()
        for worker in self.workers:
            worker.join(timeout=15)
        assert not self.worker.is_alive() and all(not worker.is_alive() for worker in self.workers)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True)
    args = parser.parse_args()
    root = Path(tempfile.mkdtemp(prefix="kafka-native-jmx-polling-"))
    print("evidence directory:", root, flush=True)
    server = None
    client = None
    proxy = None
    passed = False

    def port():
        with socket.socket() as reserved:
            reserved.bind(("127.0.0.1", 0))
            return reserved.getsockname()[1]

    def line():
        with selectors.DefaultSelector() as selector:
            selector.register(server.stdout, selectors.EVENT_READ)
            assert selector.select(15), "server readiness/oracle timeout"
            return server.stdout.readline().decode().strip()

    try:
        subprocess.run(["javac", "-J-Xmx128m", "-d", str(root), str(Path(__file__).with_name("NativeJmxFixture.java"))], check=True)
        remote_port = port()
        proxy = Proxy(remote_port)
        with (root / "server.log").open("wb") as server_log:
            server = subprocess.Popen(["java", "-Xms32m", "-Xmx128m", "-XX:ActiveProcessorCount=2",
                                       "-Djava.rmi.dgc.leaseValue=1000", "-Dsun.rmi.dgc.checkInterval=100",
                                       f"-Dfixture.remotePort={remote_port}", "-cp", str(root), "NativeJmxFixture",
                                       "server", str(port()), str(root / "object.ser"), "proxy"],
                                      stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=server_log)
            ready = line()
            assert ready.startswith("READY "), ready
            # The exported remote endpoint remains the proxy; lookup uses the
            # standard registry-only URL supported by the native command.
            url = "service:jmx:rmi:///jndi/rmi://" + ready.split("/jndi/rmi://", 1)[1]
            binary = str(Path(args.binary).resolve())
            (root / "binary-sha256.txt").write_text(hashlib.sha256(Path(binary).read_bytes()).hexdigest() + "\n")
            for attribute, minimum in [("Tick", 3), ("Slow", 2)]:
                output_path = root / (attribute + ".stdout")
                with output_path.open("wb") as output, (root / (attribute + ".stderr")).open("wb") as error:
                    client = subprocess.Popen([binary, "--output", "json", "jmx", "--jmx-url", url,
                                               "--object-name", "fixture:type=Sample", "--attributes", attribute,
                                               "--reporting-interval", "1500"], stdout=output, stderr=error)
                    decoder = json.JSONDecoder()

                    def samples():
                        text = output_path.read_text()
                        documents = []
                        while text.strip():
                            try:
                                document, end = decoder.raw_decode(text.lstrip())
                            except json.JSONDecodeError:
                                break
                            text = text.lstrip()[end:]
                            assert not document["errors"], document
                            documents += [row["value"] for row in document["data"]]
                        return documents

                    deadline = time.monotonic() + 25
                    while len(samples()) < minimum and time.monotonic() < deadline:
                        assert client.poll() is None, (attribute, client.returncode, output_path.read_text())
                        time.sleep(0.1)
                    observed = samples()
                    assert len(observed) >= minimum and all(a < b for a, b in zip(observed, observed[1:])), observed
                    client.send_signal(signal.SIGINT)
                    assert client.wait(timeout=15) == 0, (attribute, client.returncode)
                    client = None
                server.stdin.write(b"ids\n")
                server.stdin.flush()
                assert line().strip() == "IDS", "polling session survived SIGINT"
                print(f"PASS {attribute}: fresh actual samples beyond 1s lease, SIGINT exit0 and no remaining session", flush=True)
            time.sleep(0.2)
            requests = proxy.requests
            (root / "proxy-evidence.json").write_text(json.dumps(requests, indent=2))
            dirty = [item for item in requests if item.get("object") == 2 and item.get("operation") == 1]
            clean = [item for item in requests if item.get("object") == 2 and item.get("operation") == 0]
            assert len(dirty) > 8 and len(clean) == 4, (dirty, clean)
            assert sum(item["kind"] == "ack" for item in requests) >= 2, requests
            print("PASS actual independent dirty renewals during idle/slow getter, four clean calls and remote-reference DGCAck", flush=True)
            passed = True
    finally:
        if client and client.poll() is None:
            client.kill()
            client.wait()
        forced = False
        if server:
            server.stdin.close()
            try:
                server.wait(timeout=15)
            except subprocess.TimeoutExpired:
                forced = True
                server.kill()
                server.wait()
            server.stdout.close()
        if proxy:
            proxy.close()
            (root / "proxy-evidence.json").write_text(json.dumps(proxy.requests))
        (root / "cleanup.json").write_text(json.dumps({"passed": passed, "exit_code": server.returncode if server else None,
                                                        "forced": forced}))
        assert server is None or (server.returncode == 0 and not forced)


if __name__ == "__main__":
    main()
