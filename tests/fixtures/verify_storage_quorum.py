#!/usr/bin/env python3
"""Real three-controller initialization and Rust-formatted observer/voter joining.

All format and quorum mutations use the Rust binary. Official Kafka Java processes
are servers and read-only test oracles, never production runtime dependencies.
python3 tests/fixtures/verify_storage_quorum.py --kafka-home KAFKA_HOME --binary NATIVE --keep
Use --release-version 4.4-IV2 with the official 4.4.0 distribution for its production catalog.
Use --release-version 4.5-IV0 --unstable-feature-versions with that same 4.4.0 JAR
to exercise its explicitly enabled experimental metadata implementation.
"""
import argparse
import base64
import hashlib
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import tempfile
import time

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--kafka-home",type=Path,required=True)
parser.add_argument("--binary",type=Path,required=True)
parser.add_argument("--keep",action="store_true")
parser.add_argument("--release-version",default="4.3-IV0",choices=["4.3-IV0","4.4-IV0","4.4-IV1","4.4-IV2","4.5-IV0"])
parser.add_argument("--unstable-feature-versions",action="store_true")
args = parser.parse_args()
binary = args.binary.resolve()
root = Path(tempfile.mkdtemp(prefix="kafka-storage-quorum-"))
classpath = str(root)+os.pathsep+str(args.kafka_home.resolve()/"libs"/"*")
cluster = "MkU3OEVBNTcwNTJENDM2Qk"
processes,logs,configs,ports,directories = {},{}, {},{},{}

def run(command,timeout=30):
    result = subprocess.run(list(map(str,command)),text=True,capture_output=True,timeout=timeout)
    if result.returncode:
        raise AssertionError(f"command failed: {command}\n{result.stdout}\n{result.stderr}")
    return result.stdout

def native(*arguments,timeout=30):
    return run([binary,*arguments],timeout)

def java(klass,*arguments):
    return ["java","-Xms32m","-Xmx256m","-XX:ActiveProcessorCount=2","-cp",classpath,klass,*arguments]

def port():
    while True:
        with socket.socket() as sock:
            sock.bind(("127.0.0.1",0))
            candidate = sock.getsockname()[1]
        if candidate not in ports.values():
            return candidate

def meta(node):
    return dict(line.split("=",1) for line in (root/f"data-{node}"/"meta.properties").read_text().splitlines() if line and not line.startswith("#"))

def start(node):
    logs[node] = (root/f"node-{node}.log").open("a")
    command = java("kafka.Kafka",configs[node])
    command.insert(1,"-Dlog4j2.configurationFile="+str(root/"log4j2.properties"))
    processes[node] = subprocess.Popen(list(map(str,command)),stdout=logs[node],stderr=subprocess.STDOUT)

def stop(node):
    process = processes.pop(node,None)
    if process is not None:
        process.terminate()
        try:
            process.wait(timeout=20)
        except subprocess.TimeoutExpired:
            process.kill(); process.wait()
    if node in logs:
        logs.pop(node).close()

def wait_for(label,probe,timeout=120):
    deadline,last = time.monotonic()+timeout,None
    while time.monotonic() < deadline:
        failed = {node:p.returncode for node,p in processes.items() if p.poll() is not None}
        if failed:
            raise AssertionError(f"server exited during {label}: {failed}; logs in {root}")
        try:
            result = probe()
            if result:
                return result
        except (AssertionError,ValueError,KeyError,subprocess.TimeoutExpired,OSError) as error:
            last = str(error)
        time.sleep(0.3)
    raise AssertionError(f"timeout waiting for {label}: {last}")

def quorum():
    output = native("metadata-quorum","--bootstrap-controller",bootstrap,"--timeout-ms","3000","--output","json","describe","--status",timeout=15)
    values = dict(json.loads(output)["data"])
    values["CurrentVoters"] = json.loads(values["CurrentVoters"])
    values["CurrentObservers"] = json.loads(values["CurrentObservers"])
    return output,values

def voters(expected,observer=None,exclude_leader=None):
    output,state = quorum()
    if {v["id"] for v in state["CurrentVoters"]} != set(expected):
        return False
    if observer is not None and observer not in {v["id"] for v in state["CurrentObservers"]}:
        return False
    if exclude_leader is not None and int(state["LeaderId"]) == exclude_leader:
        return False
    assert state["ClusterId"] == cluster,state
    for voter in state["CurrentVoters"]:
        assert voter["directoryId"] == directories[voter["id"]],voter
    return output

def caught_up(node):
    output = native("metadata-quorum","--bootstrap-controller",bootstrap,"--timeout-ms","3000","--output","json","describe","--replication",timeout=15)
    rows = json.loads(output)["data"]
    row = next((row for row in rows if row["node_id"] == node),None)
    return output if row and row["lag"] == 0 and row["status"] in ("Follower","Leader") else False

def topic(name):
    output = native("topics","--bootstrap-server",broker,"--timeout-ms","10000","create","--topic",name,"--partitions","1","--replication-factor","1")
    proof = run(java("org.apache.kafka.tools.TopicCommand","--bootstrap-server",broker,"--describe","--topic",name))
    assert "Leader: 4" in proof and "Isr: 4" in proof,proof
    (root/(name+".txt")).write_text(output+proof)

try:
    print("binary sha256:",hashlib.sha256(binary.read_bytes()).hexdigest(),flush=True)
    (root/"log4j2.properties").write_text("status=error\nname=StorageQuorumOracle\nappender.stdout.type=Console\nappender.stdout.name=STDOUT\nappender.stdout.layout.type=PatternLayout\nappender.stdout.layout.pattern=%d %p %c - %m%n\nrootLogger.level=INFO\nrootLogger.appenderRef.stdout.ref=STDOUT\n")
    for node in (1,2,3,4,5):
        ports[node] = port()
    bootstrap = ",".join(f"127.0.0.1:{ports[node]}" for node in (1,2,3))
    broker = f"127.0.0.1:{ports[4]}"
    for node in (1,2,3):
        directories[node] = base64.urlsafe_b64encode(bytes([node])*16).decode().rstrip("=")
    initial = ",".join(f"{node}@127.0.0.1:{ports[node]}:{directories[node]}" for node in (1,2,3))
    for node in (1,2,3,4,5):
        role = "broker" if node == 4 else "controller"
        listener = "BROKER" if node == 4 else "CONTROLLER"
        config = root/f"node-{node}.properties"
        text = f"process.roles={role}\nnode.id={node}\ncontroller.listener.names=CONTROLLER\ncontroller.quorum.bootstrap.servers={bootstrap}\nlisteners={listener}://127.0.0.1:{ports[node]}\nlistener.security.protocol.map=CONTROLLER:PLAINTEXT,BROKER:PLAINTEXT\ninter.broker.listener.name=BROKER\nmetadata.log.dir={root}/data-{node}\nlog.dirs={root}/data-{node}\ncontroller.quorum.election.timeout.ms=5000\ncontroller.quorum.fetch.timeout.ms=10000\noffsets.topic.replication.factor=1\ntransaction.state.log.replication.factor=1\ntransaction.state.log.min.isr=1\n"
        if node == 4:
            text += f"advertised.listeners=BROKER://127.0.0.1:{ports[node]}\n"
        if args.unstable_feature_versions:
            text += "unstable.feature.versions.enable=true\n"
        config.write_text(text); configs[node] = config
        arguments = ["storage","format","--config",str(config),"--cluster-id",cluster,"--release-version",args.release_version]
        arguments += ["--initial-controllers",initial] if node in (1,2,3) else ["--no-initial-controllers"]
        native(*arguments)
        if node in directories:
            assert meta(node)["directory.id"] == directories[node]
        else:
            directories[node] = meta(node)["directory.id"]
        assert meta(node)["cluster.id"] == cluster
    # The same voter set/UUIDs must be embedded identically on all initial nodes.
    snapshots = [(root/f"data-{node}"/"__cluster_metadata-0"/"00000000000000000000-0000000000.checkpoint").read_bytes() for node in (1,2,3)]
    assert snapshots[0] == snapshots[1] == snapshots[2]
    run(["javac","-proc:none","-cp",classpath,"-d",root,Path(__file__).with_name("Storage44Reader.java")])
    for node in (1,2,3,5):
        reader = run(java("Storage44Reader",root/f"data-{node}"))
        level = {"4.3-IV0": 30, "4.4-IV0": 31, "4.4-IV1": 32, "4.4-IV2": 33,"4.5-IV0":34}[args.release_version]
        assert f"metadata.version={level}\n" in reader
        (root/f"reader-{node}.txt").write_text(reader)
    (root/"topology.json").write_text(json.dumps({"ports":ports,"directories":directories,"initial_controllers":initial},indent=2))
    for node in (1,2,3):
        start(node)
    (root/"initial-status.json").write_text(wait_for("three initial voters",lambda:voters({1,2,3})))
    print("PASS Rust format initializes three controller voters with matching UUIDs",flush=True)
    start(4)
    wait_for("broker ready",lambda: json.loads(native("cluster","--bootstrap-server",broker,"--timeout-ms","3000","--output","json","cluster-id",timeout=10))["data"])
    topic("initial-quorum-proof")
    start(5)
    (root/"observer-status.json").write_text(wait_for("Rust-formatted controller observer",lambda:voters({1,2,3},observer=5)))
    # Fetching as an observer precedes controller socket/API readiness. AddVoter
    # itself contacts this endpoint with ApiVersions; wait for that real path.
    endpoint5 = f"127.0.0.1:{ports[5]}"
    (root/"observer-endpoint-status.json").write_text(wait_for("new controller endpoint ready",lambda:native("metadata-quorum","--bootstrap-controller",endpoint5,"--timeout-ms","3000","--output","json","describe","--status",timeout=10)))
    mutation = native("metadata-quorum","--bootstrap-controller",bootstrap,"--timeout-ms","30000","--command-config",str(configs[5]),"--output","json","add-controller",timeout=45)
    (root/"add-controller.json").write_text(mutation)
    (root/"joined-status.json").write_text(wait_for("joined fourth voter",lambda:voters({1,2,3,5})))
    (root/"joined-replication.json").write_text(wait_for("new voter caught up",lambda:caught_up(5)))
    print("PASS Rust-formatted observer joins existing quorum via native add-controller",flush=True)
    stop(5); start(5)
    (root/"restarted-replication.json").write_text(wait_for("joined voter restart/catchup",lambda:caught_up(5)))
    stop(1)
    (root/"majority-status.json").write_text(wait_for("majority requires new voter",lambda:voters({1,2,3,5},exclude_leader=1)))
    topic("joined-voter-majority-proof")
    official = run(java("org.apache.kafka.tools.MetadataQuorumCommand","--bootstrap-controller",f"127.0.0.1:{ports[2]}","describe","--status"))
    assert '"id":5' in official.replace(" ",""),official
    (root/"official-joined-status.txt").write_text(official)
    print("PASS restarted joined voter participates in majority and topic metadata commit",flush=True)
    print("PASS multi-controller storage acceptance",flush=True)
finally:
    for node in list(processes):
        stop(node)
    if args.keep:
        print("evidence directory:",root,flush=True)
    else:
        shutil.rmtree(root)
