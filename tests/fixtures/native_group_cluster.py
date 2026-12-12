"""Owned Kafka 4.4 processes and API-key-only fault gates for finite N14 tests."""
import hashlib
import json
from pathlib import Path
import socket
import struct
import subprocess
import threading
import time

from native_broker_fixture import BrokerFixture


class KafkaGate:
    def __init__(self, owner, node, frontend, backend):
        self.owner, self.node, self.backend = owner, node, backend
        self.stop = threading.Event()
        self.armed = False
        self.drop_offset_deletes = False
        self.hit = threading.Event()
        self.release = threading.Event()
        self.requests = []
        self.connections = []
        self.workers = []
        self.lock = threading.Lock()
        self.listener = socket.socket()
        self.listener.bind(("127.0.0.1", frontend))
        self.listener.listen()
        self.listener.settimeout(0.2)
        self.acceptor = threading.Thread(target=self.accept)
        self.acceptor.start()

    def accept(self):
        while not self.stop.is_set():
            try:
                client, _ = self.listener.accept()
            except socket.timeout:
                continue
            worker = threading.Thread(target=self.forward, args=(client,))
            self.workers.append(worker)
            worker.start()

    def receive(self, stream, count):
        result = bytearray()
        while len(result) < count and not self.stop.is_set():
            try:
                data = stream.recv(count - len(result))
            except socket.timeout:
                continue
            if not data:
                return None
            result.extend(data)
        return bytes(result) if len(result) == count else None

    def forward(self, client):
        backend = None
        reverse = None
        try:
            backend = socket.create_connection(("127.0.0.1", self.backend), timeout=2)
            for stream in [client, backend]:
                stream.settimeout(0.2)
            with self.lock:
                self.connections.extend([client, backend])

            def replies():
                try:
                    while not self.stop.is_set():
                        try:
                            data = backend.recv(65536)
                        except socket.timeout:
                            continue
                        if not data:
                            break
                        client.sendall(data)
                except OSError:
                    pass
                finally:
                    try:
                        client.shutdown(socket.SHUT_RDWR)
                    except OSError:
                        pass

            reverse = threading.Thread(target=replies)
            reverse.start()
            while not self.stop.is_set():
                header = self.receive(client, 4)
                if header is None:
                    break
                length = struct.unpack(">i", header)[0]
                assert 2 <= length <= 16 * 1024 * 1024, "invalid bounded Kafka request frame"
                frame = self.receive(client, length)
                if frame is None:
                    break
                api = struct.unpack(">h", frame[:2])[0]
                # Never record request bodies, authentication frames or credentials.
                self.requests.append({"node": self.node, "api_key": api, "monotonic": time.monotonic()})
                if api == 47 and self.drop_offset_deletes:
                    self.requests[-1]["injection"] = "unforwarded transport failure"
                    break
                if self.armed and api == 47:
                    self.armed = False
                    self.hit.set()
                    self.release.wait(15)
                    # First mutation was observed but not forwarded. The old
                    # owner is now stopped; force the real client to rediscover.
                    break
                backend.sendall(header + frame)
        except OSError:
            pass
        finally:
            for stream in [client, backend]:
                if stream:
                    try:
                        stream.shutdown(socket.SHUT_RDWR)
                    except OSError:
                        pass
                    stream.close()
            if reverse:
                reverse.join(timeout=3)
                assert not reverse.is_alive()

    def close(self):
        self.stop.set()
        self.release.set()
        self.acceptor.join(timeout=3)
        self.listener.close()
        with self.lock:
            for stream in self.connections:
                try:
                    stream.shutdown(socket.SHUT_RDWR)
                except OSError:
                    pass
        for worker in self.workers:
            worker.join(timeout=5)
        assert not self.acceptor.is_alive() and all(not worker.is_alive() for worker in self.workers)


class GroupCluster(BrokerFixture):
    def __init__(self, binary, kafka_home, nodes):
        super().__init__(binary, kafka_home, keep=True)
        self.nodes = nodes
        self.processes = {}
        self.history = []
        self.proxies = {}
        self.faulted = set()

    def invoke(self, label, command, success=True, data=None, timeout=45):
        result = subprocess.run(list(map(str, command)), input=data, capture_output=True, text=True, timeout=timeout)
        assert "group-fixture-secret" not in result.stdout + result.stderr, "credential disclosure"
        (self.root / (label + ".stdout")).write_text(result.stdout)
        (self.root / (label + ".stderr")).write_text(result.stderr)
        if success:
            assert result.returncode == 0, (label, result.returncode, result.stdout, result.stderr)
        return result

    def native(self, label, *command, restricted=False, success=True, data=None, budget=8000):
        options = [self.binary, "-b", self.endpoint if restricted else self.admin_endpoint,
                   "--timeout-ms", str(budget), "--output", "json"]
        if restricted:
            options += ["--command-config", self.bob]
        return self.invoke(label, [*options, *command], success=success, data=data)

    def rows(self, label, *command, restricted=False):
        document = json.loads(self.native(label, *command, restricted=restricted).stdout)
        assert not document["errors"], document
        return document["data"]

    def start_node(self, node):
        with (self.root / f"broker-{node}-{len(self.history)}.log").open("wb") as log:
            process = subprocess.Popen(self.java_args("kafka.Kafka", self.root / f"server-{node}.properties"),
                                       stdout=log, stderr=subprocess.STDOUT)
        self.processes[node] = process
        self.history.append((node, process))

    def __enter__(self):
        try:
            (self.root / "log4j2.xml").write_text('<Configuration><Appenders><Console name="console"><PatternLayout pattern="%d %p %c %m%n"/></Console></Appenders><Loggers><Root level="warn"><AppenderRef ref="console"/></Root></Loggers></Configuration>')
            ports = {node: [self.port() for _ in range(4)] for node in range(1, self.nodes + 1)}
            voters = ",".join(f"{node}@127.0.0.1:{values[2]}" for node, values in ports.items())
            self.endpoint = ",".join(f"127.0.0.1:{values[3]}" for values in ports.values())
            self.admin_endpoint = ",".join(f"127.0.0.1:{values[0]}" for values in ports.values())
            self.bob = self.root / "bob.properties"
            self.bob.write_text("security.protocol=SASL_PLAINTEXT\nsasl.mechanism=PLAIN\nsasl.username=bob\nsasl.password=group-fixture-secret\n")
            self.java_bob = self.root / "bob-java.properties"
            self.java_bob.write_text('security.protocol=SASL_PLAINTEXT\nsasl.mechanism=PLAIN\nsasl.jaas.config=org.apache.kafka.common.security.plain.PlainLoginModule required username="bob" password="group-fixture-secret";\n')
            for node, (plain, restricted, controller, frontend) in ports.items():
                self.proxies[node] = KafkaGate(self, node, frontend, restricted)
                config = self.root / f"server-{node}.properties"
                config.write_text(f"""process.roles=broker,controller
node.id={node}
controller.quorum.voters={voters}
controller.listener.names=CONTROLLER
listeners=PLAINTEXT://127.0.0.1:{plain},RESTRICTED://127.0.0.1:{restricted},CONTROLLER://127.0.0.1:{controller}
advertised.listeners=PLAINTEXT://127.0.0.1:{plain},RESTRICTED://127.0.0.1:{frontend}
listener.security.protocol.map=PLAINTEXT:PLAINTEXT,RESTRICTED:SASL_PLAINTEXT,CONTROLLER:PLAINTEXT
inter.broker.listener.name=PLAINTEXT
sasl.enabled.mechanisms=PLAIN
listener.name.restricted.plain.sasl.jaas.config=org.apache.kafka.common.security.plain.PlainLoginModule required user_bob="group-fixture-secret";
authorizer.class.name=org.apache.kafka.metadata.authorizer.StandardAuthorizer
super.users=User:ANONYMOUS
allow.everyone.if.no.acl.found=false
log.dirs={self.root / f'data-{node}'}
offsets.topic.replication.factor={self.nodes}
offsets.topic.num.partitions=1
min.insync.replicas={min(self.nodes, 2)}
group.initial.rebalance.delay.ms=0
group.consumer.heartbeat.interval.ms=1000
group.consumer.min.heartbeat.interval.ms=1000
controlled.shutdown.enable={'false' if self.nodes > 1 else 'true'}
broker.heartbeat.interval.ms={500 if self.nodes > 1 else 2000}
broker.session.timeout.ms={3000 if self.nodes > 1 else 9000}
""")
                self.invoke(f"format-{node}", [self.binary, "storage", "format", "--config", config,
                            "--cluster-id", "MkU3OEVBNTcwNTJENDM2Qk", "--release-version", "4.4-IV0"])
                self.start_node(node)
            self.until("all brokers ready", lambda: len(self.rows("cluster-ready", "cluster", "list-endpoints")) == self.nodes)
            for resource, name, operations in [("--topic", "native-fault-topic", ["Read"]),
                                                ("--group", "native-fault-group", ["Read", "Delete"])]:
                command = ["acls", "add", resource, name, "--resource-pattern-type", "prefixed",
                           "--allow-principal", "User:bob", "--execute"]
                for operation in operations:
                    command += ["--operation", operation]
                self.rows("grant-" + name, *command)
            (self.root / "binary-sha256.txt").write_text(hashlib.sha256(self.binary.read_bytes()).hexdigest() + "\n")
            print("evidence directory:", self.root, flush=True)
            return self
        except BaseException:
            self.close()
            raise

    def until(self, label, predicate, seconds=60):
        deadline = time.monotonic() + seconds
        last = None
        while time.monotonic() < deadline:
            try:
                value = predicate()
                if value:
                    return value
            except (AssertionError, json.JSONDecodeError) as error:
                text = str(error).lower()
                if isinstance(error, json.JSONDecodeError) or not any(reason in text for reason in [
                    "transport", "all broker", "timed out", "timeout", "coordinator", "group not found",
                ]):
                    raise
                if "authorization" in text or "authentication" in text:
                    raise
                last = str(error)
            time.sleep(0.2)
        raise AssertionError((label, "bounded readiness predicate expired", last))

    def close(self):
        forced = []
        for proxy in self.proxies.values():
            proxy.close()
        for _, process in self.history:
            if process.poll() is None:
                process.terminate()
        deadline = time.monotonic() + 20
        for node, process in reversed(self.history):
            if process.poll() is None:
                try:
                    process.wait(timeout=max(0.01, deadline - time.monotonic()))
                except subprocess.TimeoutExpired:
                    forced.append(process.pid)
                    process.kill()
                    process.wait()
        (self.root / "proxy-evidence.json").write_text(json.dumps([request for proxy in self.proxies.values() for request in proxy.requests], indent=2))
        (self.root / "cleanup.json").write_text(json.dumps({"passed": self.passed, "forced_cleanup": forced,
            "processes": [{"node": node, "pid": process.pid, "exit_code": process.returncode,
                           "intentional_fault": process.pid in self.faulted} for node, process in self.history]}))
        print("evidence directory:", self.root, flush=True)
        assert all(process.poll() is not None for _, process in self.history)
        if self.passed:
            assert not forced, "successful fixture required forced cleanup; see exact owned PID evidence"
