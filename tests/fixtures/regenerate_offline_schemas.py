#!/usr/bin/env python3
"""Print the exact Rust decoder schema bundle from a local Apache Kafka clone.

Usage: python3 tests/fixtures/regenerate_offline_schemas.py /path/to/kafka
Redirect stdout to src/offline_schemas.json. Requires the pinned commit locally.
Apache Kafka schemas are licensed under Apache-2.0; this removes JSON comments,
not schema fields. See README.offline.md for provenance and attribution.
"""
import json
import re
import subprocess
import sys

COMMIT = "89ccd6a1260130e1a5ea83a0aa98a7d397482ace"
PREFIXES = {
    "cluster": "metadata/src/main/resources/common/metadata/",
    "offsets": "group-coordinator/src/main/resources/common/message/",
    "transaction": "transaction-coordinator/src/main/resources/common/message/",
    "share": "share-coordinator/src/main/resources/common/message/",
    "remote": "storage/src/main/resources/message/Remote",
}

def git(*args):
    return subprocess.check_output(["git", "-C", sys.argv[1], *args], text=True)

paths = git("ls-tree", "-r", "--name-only", COMMIT).splitlines()
bundle = {}
for group, prefix in PREFIXES.items():
    records = []
    for path in paths:
        if path.startswith(prefix) and path.endswith(".json"):
            schema = json.loads(re.sub(r"//[^\n]*", "", git("show", f"{COMMIT}:{path}")))
            if "apiKey" in schema:
                records.append(schema)
    bundle[group] = records
bundle["control"] = []
for api_key, name in enumerate(["LeaderChangeMessage", "SnapshotHeaderRecord", "SnapshotFooterRecord", "KRaftVersionRecord", "VotersRecord"], start=2):
    path = f"clients/src/main/resources/common/message/{name}.json"
    schema = json.loads(re.sub(r"//[^\n]*", "", git("show", f"{COMMIT}:{path}")))
    schema["apiKey"] = api_key
    bundle["control"].append(schema)
print(json.dumps(bundle, separators=(",", ":")), end="\n")
