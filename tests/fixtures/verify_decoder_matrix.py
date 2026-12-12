#!/usr/bin/env python3
"""Differential generated-record/version matrix against Kafka 4.3.1 serializers.

python3 tests/fixtures/verify_decoder_matrix.py --kafka-home KAFKA_HOME --binary NATIVE --keep
The Java oracle is a test asset only; all runtime decoding stays in Rust.
"""
import argparse
import base64
import hashlib
import json
import os
import re
from pathlib import Path
import shutil
import subprocess
import tempfile

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--kafka-home",type=Path,required=True)
parser.add_argument("--binary",type=Path,required=True)
parser.add_argument("--keep",action="store_true")
parser.add_argument("--export-corpus",type=Path)
parser.add_argument("--actual-log",type=Path,action="append",default=[])
args=parser.parse_args()
root=Path(tempfile.mkdtemp(prefix="kafka-decoder-version-matrix-"))
binary=args.binary.resolve()
classpath=str(root)+os.pathsep+str(args.kafka_home.resolve()/"libs"/"*")
fixtures=Path(__file__).resolve().parent
flags={"cluster":"--cluster-metadata-decoder","offsets":"--offsets-decoder","transaction":"--transaction-log-decoder","remote":"--remote-log-metadata-decoder","control":"--cluster-metadata-decoder","share":"--share-group-state-decoder"}

def run(command):
    result=subprocess.run(list(map(str,command)),text=True,capture_output=True,timeout=60)
    if result.returncode:
        raise AssertionError(f"{command}\n{result.stdout}\n{result.stderr}")
    return result.stdout

def decoded(output,group):
    line=next(line for line in output.splitlines() if line.startswith("offset:") and "{" in line)
    value=json.loads(line[line.index("{"):])
    if group in ("offsets","transaction","share"):
        return {"key":value["key"]["data"],"value":None if value["value"] is None else value["value"]["data"]}
    return {"data":value["data"]}

try:
    print("binary sha256:",hashlib.sha256(binary.read_bytes()).hexdigest(),flush=True)
    run(["javac","-proc:none","-cp",classpath,"-d",root,fixtures/"DecoderMatrixOracle.java"])
    corpus_path=root/"corpus.json"
    print(run(["java","-Xmx256m","-cp",classpath,"DecoderMatrixOracle",fixtures.parent.parent/"src"/"offline_schemas.json",corpus_path]),end="",flush=True)
    corpus=json.loads(corpus_path.read_text())
    corpus["oracle_artifacts"]={path.name:hashlib.sha256(path.read_bytes()).hexdigest()
        for path in sorted((args.kafka_home.resolve()/"libs").glob("kafka-*-4.3.1.jar"))
        if path.name in {"kafka-clients-4.3.1.jar","kafka-group-coordinator-4.3.1.jar","kafka-share-coordinator-4.3.1.jar","kafka-tools-4.3.1.jar","kafka-tools-api-4.3.1.jar"}}
    corpus_path.write_text(json.dumps(corpus,indent=2)+"\n")
    path=root/"00000000000000000000.log"
    failures=[]
    checks=0
    share_official_checks=0
    for fixture in [*corpus["fixtures"],*corpus.get("schema_only_fixtures",[])]:
        label=f"{fixture['group']}:{fixture['name']}:v{fixture['version']}"
        variants=["normal","truncated","unknown"]
        variants.extend(key for key in ("invalid_legacy_version","tombstone","unknown_key","truncated_key","missing_key","trailing_value","huge_key_length","huge_array") if key in fixture)
        for variant in variants:
            checks+=1
            path.write_bytes(base64.b64decode(fixture[variant]))
            result=subprocess.run([str(binary),"dump-log","--files",str(path),flags[fixture["group"]]],text=True,capture_output=True,timeout=30)
            if variant in ("normal","tombstone"):
                if result.returncode:
                    failures.append({"case":label,"variant":variant,"error":result.stderr})
                    continue
                actual=decoded(result.stdout,fixture["group"])
                expected=fixture["expected"] if variant == "normal" else {"key":fixture["expected"]["key"],"value":None}
                if actual != expected:
                    failures.append({"case":label,"variant":variant,"actual":actual,"expected":expected})
                if fixture["name"].startswith("Share"):
                    official=run(["java","-Xmx256m","-cp",classpath,"org.apache.kafka.tools.DumpLogSegments","--files",path,flags[fixture["group"]]])
                    line=next(line for line in official.splitlines() if " payload: " in line)
                    key,value=line.split(" key: ",1)[1].split(" payload: ",1)
                    key=json.loads(key)["data"]
                    value=None if value.strip() in ("NULL","null","<DELETE>") else json.loads(value)["data"]
                    assert {"key":key,"value":value}==expected,(label,variant,official,expected)
                    safe_label=label.replace(":","-")
                    (root/f"{safe_label}-{variant}-official.txt").write_text(official)
                    (root/f"{safe_label}-{variant}-native.txt").write_text(result.stdout+result.stderr)
                    share_official_checks+=1
            elif result.returncode == 0 or "panicked at" in result.stderr:
                failures.append({"case":label,"variant":variant,"stdout":result.stdout,"stderr":result.stderr})
        print("CHECK",label,flush=True)
    (root/"failures.json").write_text(json.dumps(failures,indent=2))
    assert not failures,f"{len(failures)} failures, see {root/'failures.json'}"
    for index,actual_log in enumerate(args.actual_log):
        native=run([binary,"dump-log","--files",actual_log,"--cluster-metadata-decoder"])
        official=run(["java","-Xmx256m","-cp",classpath,"org.apache.kafka.tools.DumpLogSegments","--files",actual_log,"--cluster-metadata-decoder"])
        native_fields,official_fields={},{}
        for output,prefix,target in [(native,"offset:",native_fields),(official,"|",official_fields)]:
            for line in output.splitlines():
                if line.startswith(prefix) and "{" in line:
                    offset=int(re.search(r"offset: (\d+)",line)[1])
                    value=json.loads(line[line.index("{"):])
                    target[offset]=value.get("data",value)
        assert native_fields and native_fields == official_fields,(actual_log,native_fields,official_fields)
        (root/f"actual-{index}-native.txt").write_text(native)
        (root/f"actual-{index}-official.txt").write_text(official)
        print(f"PASS actual quorum log: {len(native_fields)} offset field objects",flush=True)
    if args.export_corpus:
        shutil.copyfile(corpus_path,args.export_corpus)
    print(f"PASS {len(corpus['fixtures'])} official record/version cases × normal/truncated/unknown",flush=True)
    print(f"PASS {len(corpus.get('schema_only_fixtures',[]))} pinned-source-schema cases (not official binary differential)",flush=True)
    print(f"PASS {checks} native cases; {share_official_checks} Share original DumpLogSegments normal/tombstone comparisons",flush=True)
    print("Not present in oracle:",corpus["not_in_oracle"],flush=True)
finally:
    if args.keep:
        print("evidence directory:",root,flush=True)
    else:
        shutil.rmtree(root)
