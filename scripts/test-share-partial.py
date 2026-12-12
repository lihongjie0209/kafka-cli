#!/usr/bin/env python3
"""Two real brokers: mixed partition outcomes, exact failed-only retry scopes."""
import asyncio
import base64
from collections import Counter
import importlib.util
import hashlib
import json
import os
from pathlib import Path
import socket
import shutil
import struct
import subprocess
import sys
import tempfile
import time

sys.dont_write_bytecode = True

spec = importlib.util.spec_from_file_location("share_fixture", Path(__file__).with_name("test-share-completion.py"))
fixture_module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(fixture_module)


def compact_size(value):
    encoded = bytearray()
    while value >= 128:
        encoded.append((value & 127) | 128)
        value >>= 7
    encoded.append(value)
    return bytes(encoded)


class Cursor:
    def __init__(self, data):
        assert len(data) <= 262144, "oversized fixture ShareFetch frame"
        self.data, self.pos = data, 0

    def take(self, size):
        assert 0 <= size <= len(self.data) - self.pos, "truncated ShareFetch frame"
        start = self.pos
        self.pos += size
        return self.data[start:self.pos]

    def number(self, fmt):
        return struct.unpack(fmt, self.take(struct.calcsize(fmt)))[0]

    def varint(self):
        value = 0
        for shift in range(0, 35, 7):
            byte = self.number(">B")
            assert shift != 28 or byte <= 15, "overflowing fixture varint"
            value |= (byte & 127) << shift
            if byte < 128:
                return value
        raise AssertionError("invalid fixture varint")

    def array(self):
        size = self.varint() - 1
        assert 0 <= size <= min(64, len(self.data) - self.pos), "invalid fixture array length"
        return size

    def compact(self):
        size = self.varint() - 1
        return None if size == -1 else self.take(size)

    def tags(self):
        count = self.varint()
        assert count <= min(64, (len(self.data) - self.pos) // 2)
        for _ in range(count):
            self.varint()
            self.take(self.varint())


def fetch_parts(data, version):
    """Locate real partition blocks; preserve their record bytes and all tags."""
    assert version in (1, 2), ("unsupported fixture ShareFetch version", version)
    reader = Cursor(data)
    reader.take(4)  # correlation ID
    reader.tags()
    reader.take(4)  # throttle
    error = reader.number(">h")
    reader.compact()
    lock_ms = reader.number(">i")
    prefix = data[:reader.pos]
    topics = []
    for _ in range(reader.array()):
        topic = reader.take(16)
        partitions = []
        for _ in range(reader.array()):
            start = reader.pos
            partition = reader.number(">i")
            fetch_error = reader.number(">h")
            reader.compact()
            ack_error = reader.number(">h")
            reader.compact()
            reader.take(8)  # current leader ID/epoch
            reader.tags()
            records = reader.compact()
            acquired = []
            for _ in range(reader.array()):
                acquired.append((reader.number(">q"), reader.number(">q")))
                reader.take(2)  # delivery count
                reader.tags()
            reader.tags()
            partitions.append((partition, fetch_error, ack_error, records, acquired, data[start:reader.pos]))
        tag_start = reader.pos
        reader.tags()
        topics.append((topic, partitions, data[tag_start:reader.pos]))
    return prefix, topics, data[reader.pos:], error, lock_ms


def fetch_identity(context, version):
    connection, request = context
    reader = Cursor(request)
    assert reader.take(4) == struct.pack(">hh", 78, version)
    reader.take(4)
    reader.take(max(0, reader.number(">h")))
    reader.tags()
    group, member = reader.compact(), reader.compact()
    assert group and member, "missing fixture group/member identity"
    return connection, group.decode(), member.decode(), reader.number(">i")


class FetchBarrier:
    """Stage genuine p0/p1 blocks until all three real acquisitions exist.

    p2 always flows normally. Holding p1 before it reaches the client prevents
    its deliberately failed ACK from terminating Auto before p0 can be fetched.
    No broker success/error, records, CRC, or acquired range is manufactured.
    """
    def __init__(self, group="fixture-group"):
        self.seen, self.held, self.sources = set(), {}, {}
        self.topic = None
        self.topic_tags = b"\0"
        self.opened = asyncio.Event()
        self.started = None
        self.history = []
        self.error = None
        self.group, self.member = group, None
        self.sessions = {}
        self.emitted = {}

    def transform(self, data, api, version, broker, context):
        if api != 78:
            return data
        try:
            assert self.error is None, "acquisition gate already invalidated"
            connection, group, member, epoch = fetch_identity(context, version)
            assert group == self.group and self.member in (None, member), "ShareFetch group/member changed"
            self.member = member
            session = self.sessions.get(broker)
            if session is None:
                assert epoch == 0, "fixture session must start at INITIAL_EPOCH"
                self.sessions[broker] = {"connection": connection, "epoch": epoch, "closed": False}
            else:
                assert connection == session["connection"], "ShareFetch reconnected while gate active"
                assert not session["closed"], "ShareFetch after FINAL_EPOCH"
                if epoch == -1:
                    assert self.opened.is_set() and not self.held, "FINAL_EPOCH before acquisition delivery"
                    session["closed"] = True
                else:
                    assert epoch > session["epoch"], "ShareFetch session reset/reused epoch"
                    session["epoch"] = epoch
            prefix, topics, suffix, error, lock_ms = fetch_parts(data, version)
            assert not error, ("ShareFetch top-level error", error)
            assert not any(part[1] or part[2] for _, parts, _ in topics for part in parts), "ShareFetch partition error"
            identifiers = [(topic, part[0]) for topic, parts, _ in topics for part in parts]
            assert len(identifiers) == len(set(identifiers)), "duplicate ShareFetch topic/partition"
            for _, parts, _ in topics:
                identifiers = [part[0] for part in parts]
                assert len(identifiers) == len(set(identifiers)), "duplicate ShareFetch partition"
            if self.opened.is_set():
                assert not self.held, "opened gate retained replayable acquisitions"
                return data  # normal close is safe only after raw blocks are delivered/cleared
            rebuilt = []
            for topic, partitions, topic_tags in topics:
                remaining = []
                for partition, fetch_error, ack_error, records, acquired, raw in partitions:
                    if acquired:
                        assert not fetch_error and not ack_error and records
                        assert partition in (0, 1, 2) and acquired == [(0, 0)], (partition, acquired)
                        assert self.topic in (None, topic), "unexpected fixture topic UUID"
                        self.topic, self.topic_tags = topic, topic_tags
                        self.seen.add(partition)
                        self.sources[partition] = {"sha256": hashlib.sha256(raw).hexdigest(), "bytes": base64.b64encode(raw).decode(), "broker": broker}
                        if self.started is None:
                            self.started = time.monotonic()
                        assert lock_ms >= 20000, "fixture staging needs an acquisition lock longer than its 10s gate"
                        if partition in (0, 1):
                            self.held[partition] = raw
                    if partition not in (0, 1) or fetch_error or ack_error:
                        remaining.append(raw)
                rebuilt.append([topic, remaining, topic_tags])
            if self.started is not None:
                assert time.monotonic() - self.started < 10, "ShareFetch acquisition gate expired"
            if broker == 1 and self.seen == {0, 1, 2} and set(self.held) == {0, 1}:
                target = next((entry for entry in rebuilt if entry[0] == self.topic), None)
                if target is None:
                    target = [self.topic, [], self.topic_tags]
                    rebuilt.append(target)
                target[1].extend(self.held[partition] for partition in (0, 1))
                self.emitted = {partition: hashlib.sha256(self.held[partition]).hexdigest() for partition in (0, 1)}
                self.held.clear()
                self.opened.set()
            self.history.append({"broker": broker, "acquired": sorted(self.seen), "held": sorted(self.held), "opened": self.opened.is_set()})
            self.history = self.history[-32:]
            return prefix + compact_size(len(rebuilt) + 1) + b"".join(topic + compact_size(len(parts) + 1) + b"".join(parts) + tags for topic, parts, tags in rebuilt) + suffix
        except BaseException as error:
            if self.error is None:
                self.error = str(error)
            self.held.clear()
            raise

    def proof(self):
        return {"seen": sorted(self.seen), "opened": self.opened.is_set(), "sources": self.sources, "history": self.history, "error": self.error,
                "group": self.group, "member": self.member, "sessions": self.sessions, "emitted": self.emitted, "cached": sorted(self.held)}


class AckTrace:
    def __init__(self, gate):
        self.ranges = []
        self.corrupted = False
        self.gate = gate
        self.requests = []

    def transform(self, data, api, version):
        if api != 79:
            return data
        data = bytearray(data)
        request = []
        corrupting = False
        pos = 10 + max(0, struct.unpack_from(">h", data, 8)[0])

        def varint():
            nonlocal pos
            value, shift = 0, 0
            while True:
                byte = data[pos]
                pos += 1
                value |= (byte & 127) << shift
                if byte < 128:
                    return value
                shift += 7
                assert shift <= 35

        def tags():
            nonlocal pos
            for _ in range(varint()):
                varint()
                size = varint()
                pos += size

        tags()  # flexible request header
        for _ in range(2):  # group and member ID compact strings
            size = varint()
            pos += max(0, size - 1)
        pos += 4  # share session epoch
        if version >= 2:
            pos += 1  # isRenewAck
        for _ in range(varint() - 1):
            pos += 16
            for _ in range(varint() - 1):
                partition = struct.unpack_from(">i", data, pos)[0]
                pos += 4
                for _ in range(varint() - 1):
                    first, last = struct.unpack_from(">qq", data, pos)
                    self.ranges.append((partition, first, last))
                    request.append((partition, first, last))
                    if partition == 1 and not self.corrupted:
                        assert self.gate.opened.is_set() and self.gate.seen == {0, 1, 2}, self.gate.proof()
                        # Ask the real broker to acknowledge an unacquired range.
                        # It rejects only this partition; other partitions remain valid.
                        struct.pack_into(">qq", data, pos, 1_000_000, 1_000_000)
                        self.corrupted = True
                        corrupting = True
                    pos += 16
                    size = varint() - 1
                    pos += size
                    tags()
                tags()
            tags()
        tags()
        assert pos == len(data), (version, pos, len(data))
        if corrupting:
            assert {(0, 0, 0), (1, 0, 0)} <= set(request), ("fault must share an ACK with p0", request)
        self.requests.append(request)
        return bytes(data)


async def run(binary, directory, reservations, network, names):
    fixture = Path(directory)
    ports = [sock.getsockname()[1] for sock in reservations]
    proxies, servers = [], []
    for index, name in enumerate(names):
        roles = "broker,controller" if index == 0 else "broker"
        listeners = "INTERNAL://:9092,EXTERNAL://:9094" + (",CONTROLLER://:9093" if index == 0 else "")
        config = f"""process.roles={roles}
node.id={index + 1}
controller.quorum.voters=1@{names[0]}:9093
listeners={listeners}
advertised.listeners=INTERNAL://{name}:9092,EXTERNAL://127.0.0.1:{ports[index]}
listener.security.protocol.map=INTERNAL:PLAINTEXT,CONTROLLER:PLAINTEXT,EXTERNAL:SASL_PLAINTEXT
inter.broker.listener.name=INTERNAL
controller.listener.names=CONTROLLER
log.dirs=/tmp/share-logs
offsets.topic.replication.factor=1
share.coordinator.state.topic.replication.factor=1
share.coordinator.state.topic.min.isr=1
group.initial.rebalance.delay.ms=0
sasl.enabled.mechanisms=PLAIN
listener.name.external.plain.sasl.jaas.config=org.apache.kafka.common.security.plain.PlainLoginModule required user_alice="share-fixture-password";
authorizer.class.name=org.apache.kafka.metadata.authorizer.StandardAuthorizer
super.users=User:alice;User:ANONYMOUS
allow.everyone.if.no.acl.found=false
"""
        (fixture / f"server-{index}.properties").write_text(config)
        subprocess.run(["docker", "run", "--detach", "--network", network, "--name", name, "--user", "0:0", "--entrypoint", "/bin/bash", "-p", "127.0.0.1::9094", "-v", f"{fixture}:/fixture:ro", "apache/kafka:4.3.1", "-ec", f"/opt/kafka/bin/kafka-storage.sh format --cluster-id MkU3OEVBNTcwNTJENDM2Qk --config /fixture/server-{index}.properties >/tmp/format.log; exec /opt/kafka/bin/kafka-server-start.sh /fixture/server-{index}.properties"], check=True, stdout=subprocess.DEVNULL)
        mapping = subprocess.check_output(["docker", "port", name, "9094/tcp"], text=True).strip()
        proxy = fixture_module.Proxy(int(mapping.rsplit(":", 1)[1]))
        proxies.append(proxy)
        servers.append(await asyncio.start_server(proxy.connection, sock=reservations[index]))

    config = fixture / "client.properties"
    config.write_text("security.protocol=SASL_PLAINTEXT\nsasl.mechanism=PLAIN\nsasl.username=alice\nsasl.password=share-fixture-password\nrequest.timeout.ms=10000\n")
    async def cli(args, data=None, check=True):
        process = await asyncio.create_subprocess_exec(binary, "--bootstrap-server", f"127.0.0.1:{ports[0]}", "--command-config", str(config), "--timeout-ms", "10000", *args, stdin=asyncio.subprocess.PIPE, stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.PIPE)
        try:
            stdout, stderr = await asyncio.wait_for(process.communicate(data), 35)
        except BaseException:
            process.kill()
            await process.wait()
            raise
        assert b"share-fixture-password" not in stdout + stderr, "credential leak"
        if check:
            assert process.returncode == 0, (args, process.returncode, stdout.decode(), stderr.decode())
        return process.returncode, stdout, stderr

    try:
        for attempt in range(60):
            status, stdout, _ = await cli(["--output", "json", "api-versions"], check=False)
            if status == 0 and {row["broker"] for row in json.loads(stdout)["data"]} >= {1, 2}:
                break
            await asyncio.sleep(.5)
        else:
            raise AssertionError("both real brokers did not become ready")
        # Partitions 0/1 share broker1; partition2 uses broker2. One commit can
        # therefore mix p0 success/p1 failure in one broker1 ACK. Broker2's p2
        # success may be a separate earlier commit; no cross-broker batch is assumed.
        await cli(["topics", "create", "--topic", "partial", "--replica-assignment", "1,1,2"])
        await cli(["produce", "--topic", "partial", "--json", "--sync"], data=b'{"partition":0,"value":"p0"}\n{"partition":1,"value":"p1"}\n{"partition":2,"value":"p2"}\n')
        for mode in ["sync", "async", "auto"]:
            for attempt in range(12):
                status, _, _ = await cli(["verifiable-share-consumer", "--topic", "partial", "--group-id", "warm", "--max-messages", "0"], check=False)
                if status == 0:
                    break
                await asyncio.sleep(.5)
            else:
                raise AssertionError("Share coordinator warmup failed")
            group = f"partial-{mode}"
            await cli(["configs", "alter", "--entity-type", "groups", "--entity-name", group, "--add-config", "share.auto.offset.reset=earliest", "--execute"])
            # Share partitions initialize lazily. Acquire and RELEASE all three
            # first, so a partial first fetch cannot make the test fail before
            # an otherwise healthy partition has ever delivered its record.
            _, warm_stdout, _ = await cli(["verifiable-share-consumer", "--topic", "partial", "--group-id", group,
                       "--max-messages", "3", "--acknowledgement-mode", "sync", "--ack-pattern", "release"])
            warm_events = [json.loads(line) for line in warm_stdout.splitlines()]
            warm_consumed = Counter((p["partition"], offset) for e in warm_events if e["name"] == "records_consumed"
                                    for p in e["partitions"] for offset in p["offsets"])
            warm_released = Counter((p["partition"], offset) for e in warm_events if e["name"] == "offsets_acknowledged" and e["success"]
                                    for p in e["partitions"] for offset in p["offsets"])
            print(f"WARM {mode}: consumed={dict(warm_consumed)} released={dict(warm_released)}", flush=True)
            expected = {(0, 0), (1, 0), (2, 0)}
            assert set(warm_consumed) == set(warm_released) == expected, (mode, warm_events)
            assert all(e["success"] and e["ackTypeCounts"] == {"RELEASE": e["count"]}
                       for e in warm_events if e["name"] == "offsets_acknowledged"), warm_events
            for attempt in range(12):
                _, state, _ = await cli(["--output", "json", "share-groups", "describe", "--group", group, "--state"])
                rows = json.loads(state)["data"]
                if len(rows) == 1 and rows[0]["state"] == "Empty" and rows[0]["members"] == 0:
                    break
                await asyncio.sleep(.25)
            else:
                raise AssertionError(("warm member did not leave", mode, rows))
            gate = FetchBarrier(group)
            traces = [AckTrace(gate), AckTrace(gate)]
            for broker, (proxy, trace) in enumerate(zip(proxies, traces), 1):
                proxy.transform = trace.transform
                proxy.response_transform = lambda data, api, version, context, broker=broker, gate=gate: gate.transform(data, api, version, broker, context)
            args = ["verifiable-share-consumer", "--topic", "partial", "--group-id", group, "--max-messages", "3", "--acknowledgement-mode", mode]
            if mode != "auto":
                args += ["--ack-pattern", "accept"]
            measurement = asyncio.create_task(cli(args, check=False))
            readiness = asyncio.create_task(gate.opened.wait())
            try:
                await asyncio.wait([measurement, readiness], timeout=10, return_when=asyncio.FIRST_COMPLETED)
                assert gate.error is None, gate.proof()
                assert gate.opened.is_set(), ("real acquisition barrier did not open", mode, gate.proof())
                status, stdout, stderr = await measurement
                assert gate.error is None, gate.proof()
            finally:
                for task in (measurement, readiness):
                    if not task.done():
                        task.cancel()
                await asyncio.gather(measurement, readiness, return_exceptions=True)
                proof = {"gate": gate.proof(), "requests": [trace.requests for trace in traces]}
                (fixture / f"{mode}-gate.json").write_text(json.dumps(proof, indent=2))
            events = [json.loads(line) for line in stdout.splitlines()]
            (fixture / f"{mode}-events.json").write_text(json.dumps(events, indent=2))
            (fixture / f"{mode}-stderr.txt").write_bytes(stderr)
            assert status != 0, (mode, events, stderr.decode())
            assert events[-1]["name"] == "shutdown_complete", events
            delivered = Counter((p["partition"], offset) for e in events if e["name"] == "records_consumed"
                                for p in e["partitions"] for offset in p["offsets"])
            assert delivered == Counter({(0, 0): 1, (1, 0): 1, (2, 0): 1}), (mode, events)
            success = [e for e in events if e["name"] == "offsets_acknowledged" and e["success"]]
            failed = [e for e in events if e["name"] == "offsets_acknowledged" and not e["success"]]
            confirmed = [(p["partition"], offset) for e in success for p in e["partitions"] for offset in p["offsets"]]
            refused = [(p["partition"], offset) for e in failed for p in e["partitions"] for offset in p["offsets"]]
            assert Counter(confirmed) == Counter({(0, 0): 1, (2, 0): 1}), (mode, events, stderr.decode())
            assert Counter(refused) == Counter({(1, 0): 1}), (mode, events, stderr.decode())
            requests = Counter(item for trace in traces for item in trace.ranges)
            assert requests[(0, 0, 0)] == 1, requests
            assert requests[(2, 0, 0)] == 1, requests
            assert requests[(1, 0, 0)] == 2, requests  # initial failure + failed-only close retry
            assert sum(e["count"] for e in success) == 2
            print(f"PASS {mode}: 2 confirmed, 1 refused, success ranges sent once, failed range retried alone", flush=True)
            for proxy in proxies:
                proxy.transform = None
                proxy.response_transform = None
        print("PASS two-broker mixed partition acknowledgements", flush=True)
    finally:
        for server in servers:
            server.close()
            await server.wait_closed()


if __name__ == "__main__":
    binary = str(Path(sys.argv[1]).resolve())
    print("binary sha256:", hashlib.sha256(Path(binary).read_bytes()).hexdigest(), flush=True)
    network = f"kafka-share-partial-{os.getpid()}"
    names = [f"{network}-1", f"{network}-2"]
    sockets = [socket.socket(), socket.socket()]
    for sock in sockets:
        sock.bind(("127.0.0.1", 0))
        sock.listen()
    subprocess.run(["docker", "network", "create", network], check=True, stdout=subprocess.DEVNULL)
    directory = tempfile.mkdtemp(prefix="share-partial-")
    passed = False
    try:
        os.chmod(directory, 0o755)
        asyncio.run(run(binary, directory, sockets, network, names))
        passed = True
    except BaseException:
        for name in names:
            logs = subprocess.run(["docker", "logs", "--tail", "35", name], capture_output=True, text=True)
            sys.stderr.write((logs.stdout + logs.stderr).replace("share-fixture-password", "[REDACTED]"))
        raise
    finally:
        for sock in sockets:
            sock.close()
        for name in names:
            subprocess.run(["docker", "rm", "--force", "--volumes", name], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        subprocess.run(["docker", "network", "rm", network], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        if passed and os.environ.get("KAFKA_SHARE_PARTIAL_KEEP_EVIDENCE") != "1":
            shutil.rmtree(directory)
        else:
            print("evidence directory:", directory, flush=True)
