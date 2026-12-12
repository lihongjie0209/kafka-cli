#!/usr/bin/env python3
"""Generate legacy fixtures with Kafka 3.6.2, diff fields, and reject corruption.

python3 tests/fixtures/verify_legacy.py --kafka-home KAFKA_3_6_2 --binary NATIVE
Use --keep to retain official/native output and fixtures in a temporary directory.
"""
import argparse
import base64
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import zlib

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--kafka-home", type=Path, required=True)
parser.add_argument("--binary", type=Path, required=True)
parser.add_argument("--keep", action="store_true")
parser.add_argument("--export-corpus",type=Path)
args = parser.parse_args()
root = Path(tempfile.mkdtemp(prefix="kafka-legacy-differential-"))
classpath = str(root)+os.pathsep+str(args.kafka_home.resolve()/"libs"/"*")
binary = args.binary.resolve()

def run(command, ok=True):
    result = subprocess.run(list(map(str,command)),text=True,capture_output=True,timeout=60)
    if ok is True and result.returncode:
        raise AssertionError(f"command failed: {command}\n{result.stdout}\n{result.stderr}")
    if ok is False and result.returncode == 0:
        raise AssertionError(f"corruption accepted: {command}\n{result.stdout}")
    assert "panicked at" not in result.stderr
    return result.stdout+result.stderr

def fields(output):
    result = []
    for line in output.splitlines():
        if not line.startswith("|"):
            continue
        record = {}
        for name in ["offset","CreateTime","LogAppendTime","NoTimestampType","keySize","valueSize","crc"]:
            match = re.search(r"\b"+name+r": (-?\d+)",line)
            if match:
                record[name] = int(match.group(1))
        if " key: " in line:
            payload = line.split(" key: ",1)[1]
            key, value = payload.split(" payload: ",1) if " payload: " in payload else (payload,None)
            record["key"],record["value"] = key,None if value == "null" else value
        result.append(record)
    return result

try:
    corpus = []
    print("binary sha256:",hashlib.sha256(binary.read_bytes()).hexdigest(),flush=True)
    run(["javac","-proc:none","-cp",classpath,"-d",root,Path(__file__).with_name("LegacyKafkaOracle.java")])
    generated = root/"generated"
    run(["java","-cp",classpath,"LegacyKafkaOracle",generated])
    path = root/"00000000000000000041.log"
    for fixture in sorted(generated.glob("*.log")):
        shutil.copyfile(fixture,path)
        official = run(["java","-cp",classpath,"kafka.tools.DumpLogSegments","--files",path,"--print-data-log"])
        native = run([binary,"dump-log","--files",path,"--print-data-log"])
        (root/(fixture.stem+"-official.txt")).write_text(official)
        (root/(fixture.stem+"-native.txt")).write_text(native)
        expected,actual = fields(official),fields(native)
        assert len(expected) == 2 and actual == expected,(fixture.name,expected,actual)
        corpus.append({"name":fixture.name,"bytes":base64.b64encode(fixture.read_bytes()).decode(),"records":expected})
        original = fixture.read_bytes()
        # Official generated normal bytes are the source of every damage case.
        for case,damaged in [("truncated",original[:-1]),("CRC",original[:-1]+bytes([original[-1]^1]))]:
            path.write_bytes(damaged)
            run([binary,"dump-log","--files",path,"--print-data-log"],ok=False)
            diagnostic = run(["java","-cp",classpath,"kafka.tools.DumpLogSegments","--files",path,"--print-data-log"],ok=None)
            (root/(fixture.stem+"-"+case+"-official.txt")).write_text(diagnostic)
            if case == "CRC":
                assert re.search(r"is[Vv]alid: false|Exception|Error|Corrupt",diagnostic),diagnostic
            else:
                assert "invalid bytes" in diagnostic or len(fields(diagnostic)) < len(expected) or "Exception" in diagnostic,diagnostic
        # Invalid version with a valid checksum must also fail independently of CRC.
        damaged = bytearray(original)
        size = int.from_bytes(damaged[8:12],"big",signed=True)
        damaged[16] = 9
        damaged[12:16] = zlib.crc32(damaged[16:12+size]).to_bytes(4,"big")
        path.write_bytes(damaged)
        run([binary,"dump-log","--files",path,"--print-data-log"],ok=False)
        print("PASS official legacy field differential + truncation/CRC/version:",fixture.name,flush=True)
    print("PASS legacy acceptance",flush=True)
    if args.export_corpus:
        args.export_corpus.write_text(json.dumps({"kafka_version":"3.6.2","generator":"LegacyKafkaOracle.java","fixtures":corpus},indent=2)+"\n")
finally:
    if args.keep:
        print("evidence directory:",root,flush=True)
    else:
        shutil.rmtree(root)
