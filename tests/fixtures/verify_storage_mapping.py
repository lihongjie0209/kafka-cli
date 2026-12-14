#!/usr/bin/env python3
"""Check the historical Kafka 4.3.1 oracle and current native storage catalog.

Shared releases/dependencies remain exact live 4.3.1 differentials. Its default
and experimental 4.4-IV0 mapping are historical; native 4.4 results instead must
match the frozen actual Kafka 4.4.0 corpus, not a same-version 4.3.1 comparison.

Java/Python are test oracles only; production functionality is entirely Rust.
python3 tests/fixtures/verify_storage_mapping.py --kafka-home KAFKA_HOME --binary NATIVE --keep
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import shutil

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--kafka-home",type=Path,required=True)
parser.add_argument("--binary",type=Path,required=True)
parser.add_argument("--keep",action="store_true")
parser.add_argument("--export-corpus",type=Path)
args = parser.parse_args()
root = Path(tempfile.mkdtemp(prefix="kafka-storage-mapping-differential-"))
binary = args.binary.resolve()
classpath = str(root)+os.pathsep+str(args.kafka_home.resolve()/"libs"/"*")
releases = ["3.3-IV3","3.4-IV0","3.5-IV0","3.5-IV1","3.5-IV2","3.6-IV0","3.6-IV1","3.6-IV2","3.7-IV0","3.7-IV1","3.7-IV2","3.7-IV3","3.7-IV4","3.8-IV0","3.9-IV0","4.0-IV0","4.0-IV1","4.0-IV2","4.0-IV3","4.1-IV0","4.1-IV1","4.2-IV0","4.2-IV1","4.3-IV0"]
releases += ["4.4-IV0","4.2","4.3"]

def run(command,ok=True):
    result = subprocess.run(list(map(str,command)),text=True,capture_output=True,timeout=60)
    if ok and result.returncode:
        raise AssertionError(f"{command}\n{result.stdout}\n{result.stderr}")
    if not ok and result.returncode == 0:
        raise AssertionError(f"unexpected success: {command}\n{result.stdout}")
    assert "panicked at" not in result.stderr
    return result.stdout

def official(arguments,ok=True):
    return run(["java","-cp",classpath,"kafka.tools.StorageTool",*arguments],ok)

try:
    fixtures = Path(__file__).resolve().parent
    historical = json.loads((fixtures/"storage_mapping_official_corpus.json").read_text())
    latest = json.loads((fixtures/"storage_mapping_44_official_corpus.json").read_text())
    historical_mappings = {entry["release"]:entry["output"] for entry in historical["mappings"]}
    current_mappings = {entry["release"]:entry["output"] for entry in latest["mappings"]}
    corpus = {"kafka_version":"4.3.1","mappings":[],"dependencies":[]}
    print("binary sha256:",hashlib.sha256(binary.read_bytes()).hexdigest(),flush=True)
    for release in [None,*releases]:
        arguments = ["version-mapping"] + ([] if release is None else ["--release-version",release])
        expected = official(arguments)
        assert expected == historical_mappings[release],("4.3.1 oracle changed",release,expected)
        actual = run([binary,"storage",*arguments])
        if release in (None,"4.4-IV0"):
            assert actual == current_mappings[release],(release,actual,current_mappings[release])
            assert actual != expected,("expected documented 4.3/4.4 catalog difference",release)
            print("PASS historical 4.3.1 oracle + frozen actual 4.4 native mapping (not same-version):",release,flush=True)
        else:
            assert actual == expected,(release,actual,expected)
        corpus["mappings"].append({"release":release,"output":expected})
        print("PASS version-mapping:",release or "default",flush=True)
    # Keep every current 4.4 mapping strict, including aliases that the older
    # oracle rejects and experimental read-only queries (not format opt-in).
    for release,expected in current_mappings.items():
        arguments = ["version-mapping"] + ([] if release is None else ["--release-version",release])
        actual = run([binary,"storage",*arguments])
        assert actual == expected,(release,actual,expected)
    print("PASS all frozen actual Kafka 4.4 mapping outputs",flush=True)
    for name,maximum in [("kraft.version",1),("transaction.version",2),("group.version",1),("eligible.leader.replicas.version",1),("share.version",1),("streams.version",1),("metadata.version",31)]:
        levels = range(7,32) if name == "metadata.version" else range(maximum+1)
        for level in levels:
            feature = f"{name}={level}"
            arguments = ["feature-dependencies","--feature",feature]
            expected = official(arguments)
            actual = run([binary,"storage",*arguments])
            assert actual == expected,(feature,actual,expected)
            corpus["dependencies"].append({"feature":feature,"output":expected})
        print("PASS feature-dependencies:",name,flush=True)
    # These remain invalid in the historical JAR, but are real 4.4 production
    # selectors whose native success was checked against its actual corpus.
    for release in ("4.4-IV1","4.4"):
        official(["version-mapping","--release-version",release],ok=False)
    for action,flag,invalid in [("version-mapping","--release-version","4.5-IV1"),("version-mapping","--release-version","nonsense"),("feature-dependencies","--feature","streams.version=2"),("feature-dependencies","--feature","unknown.feature=1"),("feature-dependencies","--feature","metadata.version=-32768")]:
        arguments = [action,flag,invalid]
        official(arguments,ok=False)
        run([binary,"storage",*arguments],ok=False)
    run(["javac","-proc:none","-cp",classpath,"-d",root,fixtures/"OfflineKafkaOracle.java"])
    # Real format, then the official bootstrap reader, proves streams is written,
    # rather than merely displayed by the mapping command.
    for release,streams in [("4.2-IV0",False),("4.2-IV1",True),("4.3-IV0",True)]:
        data = root/release
        config = root/(release+".properties")
        config.write_text((fixtures/"offline-static.properties").read_text().replace("@DATA_DIR@",str(data)))
        run([binary,"storage","format","--config",config,"--cluster-id","MkU3OEVBNTcwNTJENDM2Qk","--release-version",release])
        reader = run(["java","-cp",classpath,"OfflineKafkaOracle","read",data])
        assert ("name='streams.version', featureLevel=1" in reader) == streams,reader
        (root/(release+"-reader.txt")).write_text(reader)
        print("PASS official bootstrap reader streams default:",release,flush=True)
    # Defaults and explicit dependencies are different concepts: the official
    # formatter allows early explicit activation when no dependency forbids it.
    overrides = []
    for implementation in ("official","native"):
        data = root/(implementation+"-override")
        config = root/(implementation+"-override.properties")
        config.write_text((fixtures/"offline-static.properties").read_text().replace("@DATA_DIR@",str(data)))
        arguments = ["format","--config",config,"--cluster-id","MkU3OEVBNTcwNTJENDM2Qk","--release-version","3.9-IV0","--feature","group.version=1","--feature","streams.version=1"]
        if implementation == "native":
            run([binary,"storage",*arguments])
        else:
            official(arguments)
        overrides.append(run(["java","-cp",classpath,"OfflineKafkaOracle","read",data]))
    assert overrides[0] == overrides[1],overrides
    print("PASS native/official bootstrap explicit override differential",flush=True)
    if args.export_corpus:
        args.export_corpus.write_text(json.dumps(corpus,indent=2)+"\n")
    print("PASS storage mapping/dependency acceptance",flush=True)
finally:
    if args.keep:
        print("evidence directory:",root,flush=True)
    else:
        shutil.rmtree(root)
