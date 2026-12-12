#!/usr/bin/env python3
"""Two real brokers: mixed partition outcomes, exact failed-only retry scopes."""
import asyncio
from collections import Counter
import importlib.util
import json
import os
from pathlib import Path
import socket
import struct
import subprocess
import sys
import tempfile

sys.dont_write_bytecode = True

spec = importlib.util.spec_from_file_location("share_fixture", Path(__file__).with_name("test-share-completion.py"))
fixture_module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(fixture_module)


class AckTrace:
    def __init__(self):
        self.ranges = []
        self.corrupted = False

    def transform(self, data, api, version):
        if api != 79:
            return data
        data = bytearray(data)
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
                    if partition == 1 and not self.corrupted:
                        # Ask the real broker to acknowledge an unacquired range.
                        # It rejects only this partition; other partitions remain valid.
                        struct.pack_into(">qq", data, pos, 1_000_000, 1_000_000)
                        self.corrupted = True
                    pos += 16
                    size = varint() - 1
                    pos += size
                    tags()
                tags()
            tags()
        tags()
        assert pos == len(data), (version, pos, len(data))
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
        # therefore mix successes/failures both within and across broker responses.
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
            await cli(["verifiable-share-consumer", "--topic", "partial", "--group-id", group,
                       "--max-messages", "3", "--acknowledgement-mode", "sync", "--ack-pattern", "release"])
            traces = [AckTrace(), AckTrace()]
            for proxy, trace in zip(proxies, traces):
                proxy.transform = trace.transform
            args = ["verifiable-share-consumer", "--topic", "partial", "--group-id", group, "--max-messages", "3", "--acknowledgement-mode", mode]
            if mode != "auto":
                args += ["--ack-pattern", "accept"]
            status, stdout, stderr = await cli(args, check=False)
            events = [json.loads(line) for line in stdout.splitlines()]
            assert status != 0, (mode, events, stderr.decode())
            assert events[-1]["name"] == "shutdown_complete", events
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
        print("PASS two-broker mixed partition acknowledgements", flush=True)
    finally:
        for server in servers:
            server.close()
            await server.wait_closed()


if __name__ == "__main__":
    binary = str(Path(sys.argv[1]).resolve())
    network = f"kafka-share-partial-{os.getpid()}"
    names = [f"{network}-1", f"{network}-2"]
    sockets = [socket.socket(), socket.socket()]
    for sock in sockets:
        sock.bind(("127.0.0.1", 0))
        sock.listen()
    subprocess.run(["docker", "network", "create", network], check=True, stdout=subprocess.DEVNULL)
    try:
        with tempfile.TemporaryDirectory(prefix="share-partial-") as directory:
            os.chmod(directory, 0o755)
            asyncio.run(run(binary, directory, sockets, network, names))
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
