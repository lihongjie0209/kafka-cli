#!/usr/bin/env python3
"""Real Kafka Share callbacks, delayed protocol results, shutdown and ACL boundaries."""
import asyncio
import json
import os
from pathlib import Path
import signal
import socket
import struct
import subprocess
import sys
import tempfile
import time


class Proxy:
    def __init__(self, target):
        self.target = target
        self.mode = "normal"
        self.first_ack = False
        self.on_ack = None
        self.transform = None
        self.response_transform = None
        self.connections = 0
        self.tasks = set()

    async def connection(self, reader, writer):
        upstream, backend = await asyncio.open_connection("127.0.0.1", self.target)
        self.connections += 1
        connection_id = self.connections
        requests = {}
        lock = asyncio.Lock()
        delayed = set()

        async def frame(source):
            size = struct.unpack(">i", await source.readexactly(4))[0]
            assert 0 <= size <= 100_000_000
            return await source.readexactly(size)

        async def write(destination, data):
            destination.write(struct.pack(">i", len(data)) + data)
            await destination.drain()

        async def requests_loop():
            while True:
                data = await frame(reader)
                api, version, correlation = struct.unpack_from(">hhi", data)
                requests[correlation] = (api, version, self.response_transform,
                                         data if api == 78 and self.response_transform else None)
                if api == 79 and self.mode == "drop":
                    continue
                if api == 79 and self.on_ack:
                    hook, self.on_ack = self.on_ack, None
                    await hook()
                if self.transform:
                    data = self.transform(data, api, version)
                await write(backend, data)

        async def deliver(data, delay):
            await asyncio.sleep(delay)
            async with lock:
                await write(writer, data)

        async def responses_loop():
            while True:
                data = await frame(upstream)
                correlation = struct.unpack_from(">i", data)[0]
                api, version, response_transform, request = requests.pop(correlation)
                if response_transform:
                    data = response_transform(data, api, version, (connection_id, request))
                delay = 0
                if api == 79 and self.mode == "delay" and not self.first_ack:
                    self.first_ack = True
                    delay = 1
                task = asyncio.create_task(deliver(data, delay))
                delayed.add(task)
                task.add_done_callback(delayed.discard)

        tasks = [asyncio.create_task(requests_loop()), asyncio.create_task(responses_loop())]
        self.tasks.update(tasks)
        try:
            await asyncio.wait(tasks, return_when=asyncio.FIRST_COMPLETED)
        finally:
            for task in tasks + list(delayed):
                task.cancel()
            await asyncio.gather(*tasks, *delayed, return_exceptions=True)
            self.tasks.difference_update(tasks)
            writer.close()
            backend.close()


async def matrix(binary, fixture, port, proxy):
    bootstrap = f"127.0.0.1:{port}"
    admin = fixture / "admin.properties"
    reader = fixture / "reader.properties"
    consumer = fixture / "consumer.properties"
    for path, user in [(admin, "alice"), (reader, "reader"), (consumer, "alice")]:
        path.write_text(f"security.protocol=SASL_PLAINTEXT\nsasl.mechanism=PLAIN\nsasl.username={user}\nsasl.password=share-fixture-password\nrequest.timeout.ms=5000\n")
    consumer.write_text(consumer.read_text() + "max.poll.records=1\n")

    def command(args, config=admin):
        return [binary, "--bootstrap-server", bootstrap, "--command-config", str(config), "--timeout-ms", "5000", *args]

    async def cli(args, config=admin, data=None, check=True):
        process = await asyncio.create_subprocess_exec(*command(args, config), stdin=asyncio.subprocess.PIPE, stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.PIPE)
        try:
            stdout, stderr = await asyncio.wait_for(process.communicate(data), 25)
        except BaseException:
            process.kill()
            await process.wait()
            raise
        assert b"share-fixture-password" not in stdout + stderr, "credential leak"
        if check:
            assert process.returncode == 0, (args, process.returncode, stdout.decode(), stderr.decode())
        return process.returncode, stdout, stderr

    for attempt in range(60):
        if (await cli(["topics", "list"], check=False))[0] == 0:
            break
        await asyncio.sleep(.5)
    else:
        raise AssertionError("broker not ready")
    for topic in ["events", "denied-events"]:
        await cli(["topics", "create", "--topic", topic, "--partitions", "1", "--replication-factor", "1"])
        await cli(["produce", "--topic", topic, "--sync"], data=b"0\n1\n2\n3\n4\n5\n6\n7\n")

    async def reset(group):
        await cli(["configs", "alter", "--entity-type", "groups", "--entity-name", group, "--add-config", "share.auto.offset.reset=earliest", "--execute"])

    async def consume(mode, group, config=consumer, topic="events", interrupt=False, expected=True, max_messages=8, expected_error=None):
        await reset(group)
        args = ["verifiable-share-consumer", "--topic", topic, "--group-id", group, "--max-messages", str(max_messages), "--acknowledgement-mode", mode]
        if mode != "auto":
            args += ["--ack-pattern", "accept"]
        process = await asyncio.create_subprocess_exec(*command(args, config), stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.PIPE)
        events = []
        sent_signal = False
        async def collect():
            nonlocal sent_signal
            async for line in process.stdout:
                event = json.loads(line)
                events.append(event)
                if interrupt and not sent_signal and sum(e["name"] == "records_consumed" for e in events) >= 2:
                    process.send_signal(signal.SIGINT)
                    sent_signal = True
        stderr_task = asyncio.create_task(process.stderr.read())
        try:
            await asyncio.wait_for(collect(), 35)
            await process.wait()
        except BaseException:
            process.kill()
            await process.wait()
            stderr = await stderr_task
            diagnostic = json.dumps({"group": group, "mode": mode, "sent_signal": sent_signal,
                                     "events": events, "stderr": stderr.decode(errors="replace")})
            sys.stderr.write("Share consumer collection failed: " + diagnostic.replace("share-fixture-password", "[REDACTED]") + "\n")
            raise
        stderr = await stderr_task
        assert b"share-fixture-password" not in stderr, "credential leak"
        assert process.returncode == 0 if expected else process.returncode != 0, (group, process.returncode, events, stderr.decode())
        callbacks = [e for e in events if e["name"] == "offsets_acknowledged"]
        if expected_error:
            assert expected_error in stderr.decode() or any(expected_error in e.get("error", "") for e in callbacks), (group, events, stderr.decode())
        if expected:
            assert callbacks and all(e["success"] for e in callbacks), events
            offsets = [(p["topic"], p["partition"], offset) for e in callbacks for p in e["partitions"] for offset in p["offsets"]]
            assert len(offsets) == len(set(offsets)), events
            assert sum(e["count"] for e in callbacks) == len(offsets), events
            assert events[-1]["name"] == "shutdown_complete", events
            if not interrupt:
                assert len(offsets) == 8, events
        (fixture / f"{group}.jsonl").write_text("\n".join(json.dumps(e) for e in events) + "\n")
        print(f"PASS {group}: status={process.returncode}, callbacks={len(callbacks)}", flush=True)
        return events

    # Initialize Share state topics and coordinator before the bounded fault tests.
    for attempt in range(12):
        status, _, warm_error = await cli(["verifiable-share-consumer", "--topic", "events", "--group-id", "warmup", "--max-messages", "0"], check=False)
        if status == 0:
            break
        await asyncio.sleep(.5)
    else:
        raise AssertionError(f"Share coordinator did not become ready: {warm_error.decode()}")

    for mode in ["auto", "sync", "async"]:
        proxy.mode, proxy.first_ack = "delay", False
        events = await consume(mode, f"mode-{mode}")
        first_ack = next(i for i, e in enumerate(events) if e["name"] == "offsets_acknowledged")
        consumed_before_ack = sum(e["name"] == "records_consumed" for e in events[:first_ack])
        if mode == "sync":
            assert consumed_before_ack == 1, events
        else:
            assert consumed_before_ack >= 2, "async mode blocked polling until broker completion"

    proxy.mode, proxy.first_ack = "delay", False
    events = await consume("async", "shutdown-pending", interrupt=True, max_messages=-1)
    shutdown = next(i for i, e in enumerate(events) if e["name"] == "shutdown_requested")
    assert any(e["name"] == "offsets_acknowledged" for e in events[shutdown + 1:]), events

    proxy.mode = "drop"
    started = time.monotonic()
    events = await consume("async", "timeout-pending", expected=False)
    assert time.monotonic() - started < 20
    assert any(e["name"] == "offsets_acknowledged" and not e["success"] and "timed out" in e["error"] for e in events), events
    assert not any(e["name"] == "offsets_acknowledged" and e["success"] for e in events), events
    assert events[-1]["name"] == "shutdown_complete", events
    proxy.mode = "normal"

    await cli(["acls", "add", "--topic", "events", "--allow-principal", "User:reader", "--operation", "Read", "--execute"])
    await consume("async", "acl-group-denied", config=reader, expected=False, expected_error="GroupAuthorizationFailed")
    await cli(["acls", "add", "--group", "acl-topic-denied", "--allow-principal", "User:reader", "--operation", "Read", "--execute"])
    await consume("async", "acl-topic-denied", config=reader, topic="denied-events", expected=False, expected_error="TopicAuthorizationFailed")

    group = "acl-callback-failed"
    await cli(["acls", "add", "--group", group, "--allow-principal", "User:reader", "--operation", "Read", "--execute"])
    async def deny_ack():
        await cli(["acls", "add", "--group", group, "--deny-principal", "User:reader", "--operation", "Read", "--execute"])
        await asyncio.sleep(.2)
    proxy.on_ack = deny_ack
    events = await consume("async", group, config=reader, expected=False, expected_error="GroupAuthorizationFailed")
    assert any(e["name"] == "offsets_acknowledged" and not e["success"] for e in events), events
    assert not any(e["name"] == "offsets_acknowledged" and e["success"] for e in events), events
    print("PASS Share async completion and ACL matrix", flush=True)


async def run(binary, fixture, reserved):
    port = reserved.getsockname()[1]
    name = f"kafka-cli-share-{os.getpid()}"
    config = f"""process.roles=broker,controller
node.id=1
controller.quorum.voters=1@localhost:9093
listeners=INTERNAL://:9092,CONTROLLER://:9093,EXTERNAL://:9094
advertised.listeners=INTERNAL://localhost:9092,EXTERNAL://127.0.0.1:{port}
listener.security.protocol.map=INTERNAL:PLAINTEXT,CONTROLLER:PLAINTEXT,EXTERNAL:SASL_PLAINTEXT
inter.broker.listener.name=INTERNAL
controller.listener.names=CONTROLLER
log.dirs=/tmp/share-logs
offsets.topic.replication.factor=1
share.coordinator.state.topic.replication.factor=1
share.coordinator.state.topic.min.isr=1
group.initial.rebalance.delay.ms=0
sasl.enabled.mechanisms=PLAIN
listener.name.external.plain.sasl.jaas.config=org.apache.kafka.common.security.plain.PlainLoginModule required user_alice="share-fixture-password" user_reader="share-fixture-password";
authorizer.class.name=org.apache.kafka.metadata.authorizer.StandardAuthorizer
super.users=User:alice;User:ANONYMOUS
allow.everyone.if.no.acl.found=false
"""
    (fixture / "server.properties").write_text(config)
    os.chmod(fixture, 0o755)
    try:
        subprocess.run(["docker", "run", "--detach", "--name", name, "--user", "0:0", "--entrypoint", "/bin/bash", "-p", "127.0.0.1::9094", "-v", f"{fixture}:/fixture:ro", "apache/kafka:4.3.1", "-ec", "/opt/kafka/bin/kafka-storage.sh format --cluster-id MkU3OEVBNTcwNTJENDM2Qk --config /fixture/server.properties >/tmp/format.log; exec /opt/kafka/bin/kafka-server-start.sh /fixture/server.properties"], check=True, stdout=subprocess.DEVNULL)
        mapping = subprocess.check_output(["docker", "port", name, "9094/tcp"], text=True).strip()
        proxy = Proxy(int(mapping.rsplit(":", 1)[1]))
        async with await asyncio.start_server(proxy.connection, sock=reserved):
            await matrix(binary, fixture, port, proxy)
    except BaseException:
        logs = subprocess.run(["docker", "logs", "--tail", "50", name], capture_output=True, text=True)
        sys.stderr.write((logs.stdout + logs.stderr).replace("share-fixture-password", "[REDACTED]"))
        raise
    finally:
        subprocess.run(["docker", "rm", "--force", "--volumes", name], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


if __name__ == "__main__":
    binary = str(Path(sys.argv[1]).resolve())
    with tempfile.TemporaryDirectory(prefix="kafka-share-completion-") as directory:
        reserved = socket.socket()
        reserved.bind(("127.0.0.1", 0))
        reserved.listen()
        asyncio.run(run(binary, Path(directory), reserved))
