#!/usr/bin/env python3
"""Dedicated disposable broker feature mutations and independent Java readback."""
import argparse
import json
import re
import time
from native_broker_fixture import BrokerFixture


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True)
    parser.add_argument("--kafka-home", required=True)
    parser.add_argument("--keep", action="store_true")
    args = parser.parse_args()
    with BrokerFixture(args.binary, args.kafka_home, keep=args.keep) as fixture:
        counter = 0
        evidence = []

        def state():
            nonlocal counter
            counter += 1
            _, output = fixture.cli(f"state-{counter}", "-b", fixture.endpoint, "--output", "json", "features", "describe")
            rows = json.loads(output)["data"]
            native = {row["feature"]: row["finalized_version_level"] for row in rows}
            _, oracle = fixture.java(f"oracle-{counter}", "org.apache.kafka.tools.FeatureCommand",
                                     "--bootstrap-server", fixture.endpoint, "describe")
            for name, level in native.items():
                line = next((line for line in oracle.splitlines()
                             if re.match(r"Feature: " + re.escape(name) + r"\s", line)), None)
                assert line is not None, (name, oracle)
                match = re.search(r"FinalizedVersionLevel: (\S+)", line)
                assert match, line
                if name == "metadata.version":
                    assert level == 30 and match[1] == "4.3-IV0", (level, line)
                else:
                    assert int(match[1]) == level, (name, level, line)
            return native

        initial = state()
        assert initial["streams.version"] == 1
        for label, action, expected in [
            ("downgrade", ["downgrade", "--feature", "streams.version=0"], 0),
            ("upgrade", ["upgrade", "--feature", "streams.version=1"], 1),
            ("disable", ["disable", "--feature", "streams.version"], 0),
            ("restore", ["upgrade", "--feature", "streams.version=1"], 1),
            ("unsafe-downgrade", ["downgrade", "--feature", "streams.version=0", "--unsafe"], 0),
            ("unsafe-restore", ["upgrade", "--feature", "streams.version=1"], 1),
        ]:
            fixture.cli(label, "-b", fixture.endpoint, "features", *action)
            deadline = time.monotonic() + 20
            while True:
                after = state()
                if after["streams.version"] == expected:
                    break
                assert time.monotonic() < deadline, (label, after)
                time.sleep(0.2)
            evidence.append(dict(case=label, finalized=after))
        for label, action, rejected in [
            ("dry-run", ["downgrade", "--feature", "streams.version=0", "--dry-run"], False),
            ("unsupported", ["upgrade", "--feature", "streams.version=2"], True),
            ("unknown", ["upgrade", "--feature", "unknown.feature=1"], True),
            ("wrong-direction", ["upgrade", "--feature", "streams.version=0"], True),
            ("negative", ["downgrade", "--feature", "streams.version=-1"], True),
            ("metadata-loss", ["downgrade", "--metadata", "4.2-IV1"], True),
        ]:
            before = state()
            code, output = fixture.cli(label, "-b", fixture.endpoint, "features", *action, success=False)
            assert (code != 0) == rejected, (label, code, output)
            assert state() == before, (label, "finalized levels changed")
            evidence.append(dict(case=label, rejected=rejected, unchanged=True))
        (fixture.root / "features-levels-summary.json").write_text(json.dumps(evidence, indent=2) + "\n")
        print("PASS feature mutation/readback cases:", len(evidence), flush=True)


if __name__ == "__main__":
    main()
