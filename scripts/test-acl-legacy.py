#!/usr/bin/env python3
"""Test-only Kafka 3.6 ACL authorization with real v1/v2 wire requests.

The proxy only lowers ACL ApiVersions maxima; all ACL replies and authorization
decisions come unchanged from the real broker. No feature runtime uses Python.
"""
import json
import os
from pathlib import Path
import socket
import socketserver
import struct
import subprocess
import sys
import tempfile
import threading
import time


def port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


def exact(sock, size):
    result = bytearray()
    while len(result) < size:
        chunk = sock.recv(size - len(result))
        if not chunk:
            raise EOFError()
        result.extend(chunk)
    return result


def varint(data, at):
    value = shift = 0
    while True:
        byte = data[at]
        at += 1
        value |= (byte & 127) << shift
        if byte < 128:
            return value, at
        shift += 7
        assert shift < 35


def lower_acl_versions(data, version, maximum):
    at = 6  # correlation ID + error code; ApiVersions has response header v0
    if version >= 3:
        count, at = varint(data, at)
        count -= 1
    else:
        count = struct.unpack_from(">i", data, at)[0]
        at += 4
    for _ in range(count):
        key, minimum, highest = struct.unpack_from(">hhh", data, at)
        if key in (29, 30, 31):
            assert minimum <= maximum
            struct.pack_into(">h", data, at + 4, min(highest, maximum))
        at += 6
        if version >= 3:
            tags, at = varint(data, at)
            for _ in range(tags):
                _, at = varint(data, at)
                size, at = varint(data, at)
                at += size
    return data


class Proxy(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True


class Forward(socketserver.BaseRequestHandler):
    def handle(self):
        try:
            with socket.create_connection(self.server.target, timeout=10) as upstream:
                while True:
                    frame = exact(self.request, 4)
                    request = exact(self.request, struct.unpack(">i", frame)[0])
                    key, version = struct.unpack_from(">hh", request)
                    self.server.trace.append((key, version))
                    upstream.sendall(frame + request)
                    response = exact(upstream, struct.unpack(">i", exact(upstream, 4))[0])
                    if key == 18 and self.server.maximum:
                        response = lower_acl_versions(response, version, self.server.maximum)
                    self.request.sendall(struct.pack(">i", len(response)) + response)
        except (EOFError, OSError):
            pass


def main():
    binary, home = map(Path, sys.argv[1:3])
    binary = binary.resolve()
    with tempfile.TemporaryDirectory(prefix="kafka-legacy-acl-") as directory:
        root = Path(directory)
        broker_port, controller_port, internal_port = port(), port(), port()
        broker_proxy = Proxy(("127.0.0.1", 0), Forward)
        controller_proxy = Proxy(("127.0.0.1", 0), Forward)
        for proxy, target in [(broker_proxy, broker_port), (controller_proxy, controller_port)]:
            proxy.target = ("127.0.0.1", target)
            proxy.maximum = 0
            proxy.trace = []
            threading.Thread(target=proxy.serve_forever, daemon=True).start()
        bootstrap = f"127.0.0.1:{broker_proxy.server_address[1]}"
        config = root / "server.properties"
        config.write_text(f"""process.roles=broker,controller
node.id=1
controller.quorum.voters=1@127.0.0.1:{controller_port}
listeners=INTERNAL://127.0.0.1:{internal_port},SASL://127.0.0.1:{broker_port},CONTROLLER://127.0.0.1:{controller_port}
advertised.listeners=INTERNAL://127.0.0.1:{internal_port},SASL://{bootstrap}
listener.security.protocol.map=INTERNAL:PLAINTEXT,SASL:SASL_PLAINTEXT,CONTROLLER:PLAINTEXT
controller.listener.names=CONTROLLER
inter.broker.listener.name=INTERNAL
sasl.enabled.mechanisms=PLAIN
listener.name.sasl.plain.sasl.jaas.config=org.apache.kafka.common.security.plain.PlainLoginModule required user_admin="legacy-fixture-secret" user_bob="legacy-fixture-secret";
authorizer.class.name=org.apache.kafka.metadata.authorizer.StandardAuthorizer
super.users=User:admin;User:ANONYMOUS
allow.everyone.if.no.acl.found=false
log.dirs={root / 'data'}
offsets.topic.replication.factor=1
""")
        for user in ("admin", "bob"):
            (root / f"{user}.properties").write_text(f"security.protocol=SASL_PLAINTEXT\nsasl.mechanism=PLAIN\nsasl.username={user}\nsasl.password=legacy-fixture-secret\n")
        env = dict(os.environ, KAFKA_HEAP_OPTS="-Xms128m -Xmx256m")
        subprocess.run([home / "bin/kafka-storage.sh", "format", "-t", "MkU3OEVBNTcwNTJENDM2Qk", "-c", config], env=env, check=True, capture_output=True)
        with (root / "server.log").open("wb") as log:
            server = subprocess.Popen([home / "bin/kafka-server-start.sh", config], env=env, stdout=log, stderr=log)
            try:
                def cli(args, user="admin", success=True, controller=False):
                    target = ["--bootstrap-controller", f"127.0.0.1:{controller_proxy.server_address[1]}"] if controller else ["--bootstrap-server", bootstrap, "--command-config", str(root / f"{user}.properties")]
                    command = [args[0], *target, *args[1:]] if controller else [*target, *args]
                    result = subprocess.run([binary, "--timeout-ms", "5000", "--output", "json", *command], capture_output=True, text=True, timeout=20)
                    assert "legacy-fixture-secret" not in result.stdout + result.stderr
                    assert result.returncode == 0 if success else result.returncode != 0, (args, result.stdout, result.stderr)
                    return result

                for _ in range(90):
                    try:
                        cli(["topics", "list"])
                        break
                    except AssertionError:
                        assert server.poll() is None, "Kafka exited"
                        time.sleep(.5)
                else:
                    raise AssertionError("Kafka readiness timeout")
                for maximum in (1, 2):
                    broker_proxy.maximum = maximum
                    broker_proxy.trace.clear()
                    topic = f"legacy-v{maximum}"
                    token = f"legacy-token-v{maximum}"
                    for resource in (["--topic", topic], ["--delegation-token", token]):
                        mutation = ["--allow-principal", "User:bob", "--operation", "Describe"]
                        cli(["acls", "add", *resource, *mutation, "--execute"])
                        assert json.loads(cli(["acls", "list", *resource]).stdout)["data"]
                        for action, flags in [("list", []), ("remove", mutation), ("remove", [*mutation, "--execute"])]:
                            denied = cli(["acls", action, *resource, *flags], user="bob", success=False)
                            assert "authoriz" in (denied.stdout + denied.stderr).lower() or "error 31" in denied.stderr
                        assert json.loads(cli(["acls", "list", *resource]).stdout)["data"], "denied delete changed ACL"
                        cli(["acls", "remove", *resource, *mutation, "--execute"])
                        assert json.loads(cli(["acls", "list", *resource]).stdout)["data"] == []
                    before = len(broker_proxy.trace)
                    unsupported = cli(["acls", "list", "--user-principal", "User:owner"], success=False)
                    assert "DescribeAcls v3" in unsupported.stderr
                    assert not any(key in (29, 30, 31) for key, _ in broker_proxy.trace[before:])
                    for key in (29, 30, 31):
                        assert (key, maximum) in broker_proxy.trace, (key, maximum, broker_proxy.trace)
                    assert all(v <= maximum for key, v in broker_proxy.trace if key in (29, 30, 31))
                    print(f"PASS Kafka 3.6.2 real ACL v{maximum}: native/topic + wire/token CRUD, empty-success, bob query/preview/delete refused, USER v3 blocked", flush=True)
                for args in (["cluster", "cluster-id"], ["features", "describe"], ["reassign", "list"]):
                    error = cli(args, success=False, controller=True)
                    assert "DescribeCluster v1" in error.stderr, error.stderr
                assert controller_proxy.trace and all(key == 18 for key, _ in controller_proxy.trace), controller_proxy.trace
                print("PASS real Kafka 3.6.2 old-controller capability error; no Metadata fallback", flush=True)
            finally:
                server.terminate()
                try:
                    server.wait(timeout=20)
                except subprocess.TimeoutExpired:
                    server.kill()
                    server.wait()
                for proxy in (broker_proxy, controller_proxy):
                    proxy.shutdown()
                    proxy.server_close()


if __name__ == "__main__":
    main()
