#!/usr/bin/env python3
"""Real Kafka offload, local eviction and Rust/original ListOffsets comparison."""
import argparse
import json
from pathlib import Path
import re
import subprocess
import tempfile
import time
from native_broker_fixture import BrokerFixture

def main(args):
    with tempfile.TemporaryDirectory(prefix="kafka-tiered-plugin-") as directory:
        build = Path(directory)
        source = Path(__file__).with_name("FixtureRemoteStorage.java")
        subprocess.run(["javac", "-cp", str(args.kafka_home / "libs" / "*"), "-d", str(build), str(source)], check=True)
        plugin = build / "fixture.jar"
        subprocess.run(["jar", "cf", str(plugin), "-C", str(build), "FixtureRemoteStorage.class"], check=True)
        remote = build / "remote"
        properties = (f"remote.log.storage.system.enable=true\nremote.log.storage.manager.class.name=FixtureRemoteStorage\n"
                      f"remote.log.storage.manager.class.path={plugin}\nrsm.config.dir={remote}\n"
                      "remote.log.metadata.manager.listener.name=PLAINTEXT\n"
                      "rlmm.config.remote.log.metadata.topic.replication.factor=1\n"
                      "rlmm.config.remote.log.metadata.topic.num.partitions=1\n"
                      "remote.log.manager.task.interval.ms=500\nlog.retention.check.interval.ms=500\n")
        with BrokerFixture(args.binary, args.kafka_home, args.keep, extra_properties=properties) as fixture:
            base = ["-b", fixture.endpoint, "--output", "json"]
            code, text = fixture.cli("create", *base, "topics", "create", "--topic", "tiered-proof", "--partitions", "1", "--replication-factor", "1",
                        "--config", "remote.storage.enable=true", "--config", "segment.bytes=1048576", "--config", "local.retention.bytes=1", success=False)
            if code != 0:
                _, original = fixture.java("create-diagnostic", "org.apache.kafka.tools.TopicCommand", "--bootstrap-server", fixture.endpoint,
                              "--create", "--topic", "tiered-proof", "--partitions", "1", "--replication-factor", "1",
                              "--config", "remote.storage.enable=true", "--config", "segment.bytes=1048576", "--config", "local.retention.bytes=1", success=False)
                raise AssertionError((text, original))
            records = "".join(f"remote-proof-{index:03d}-" + "x" * 16384 + "\n" for index in range(160)).encode()
            fixture.cli("produce", *base, "produce", "--topic", "tiered-proof", "--sync", input=records)
            def offset(kind, label):
                _, text = fixture.cli(label, *base, "offsets", "--topic", "tiered-proof", "--time", kind)
                rows = json.loads(text)["data"]
                assert len(rows) == 1 and not rows[0]["error"], text
                return rows[0]["offset"]
            deadline = time.monotonic() + 120
            while time.monotonic() < deadline:
                earliest_local = offset("earliest-local", "local-poll")
                if earliest_local > 0 and list(remote.glob("*/offsets")):
                    break
                time.sleep(1)
            else:
                raise AssertionError("no real offload/local eviction observed")
            proof = {}
            for name, sentinel in [("earliest", -2), ("latest", -1), ("earliest-local", -4), ("latest-tiered", -5), ("earliest-pending-upload", -6), ("max-timestamp", -3)]:
                native = offset(name, "native-" + name)
                _, text = fixture.java("official-" + name, "org.apache.kafka.tools.GetOffsetShell", "--bootstrap-server", fixture.endpoint,
                                       "--topic", "tiered-proof", "--time", str(sentinel))
                match = re.search(r"(?m)^tiered-proof:0:(-?\d+)$", text)
                assert match and native == int(match[1]), (name, native, text)
                proof[name] = native
            assert proof["earliest"] == 0 and proof["latest"] == 160, proof
            assert 0 < proof["earliest-local"] < 160 and proof["latest-tiered"] >= 0, proof
            # Earliest data must now come from remote storage, not a retained
            # first local segment. Verify physical absence as well as payload.
            assert not (fixture.directories[0] / "tiered-proof-0" / "00000000000000000000.log").exists()
            _, text = fixture.cli("remote-read", *base, "consume", "--topic", "tiered-proof", "--partition", "0", "--from-beginning",
                                 "--max-messages", "1", "--timeout-ms", "10000")
            assert "remote-proof-000-" in text, text
            proof["offloaded_segments"] = [path.read_text() for path in remote.glob("*/offsets")]
            (fixture.root / "tiered-proof.json").write_text(json.dumps(proof, indent=2))
            print("PASS real offload, physical local eviction, remote fetch and six native/original offsets", proof, flush=True)

if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--kafka-home", type=Path, required=True)
    parser.add_argument("--keep", action="store_true")
    main(parser.parse_args())
