#!/usr/bin/env python3
"""Real RF=2 data + Fetch-frame faults, compared with Kafka's original verifier.

python3 tests/fixtures/verify_replica_faults.py --kafka-home KAFKA_4_3_1 --binary NATIVE --keep
The proxy is test-only. Brokers replicate on a separate, unmodified listener.
All production client behavior under test is in the Rust binary.
"""
import argparse
import asyncio
import base64
import contextlib
import hashlib
import json
from pathlib import Path
import re
import shutil
import signal
import socket
import struct
import tempfile
import time

TOPIC="replica-frame-fault-proof"
MARKER=b"replica-frame-proof-"
FRAME_LIMIT=64*1024*1024

def crc32c(data):
    value=0xffffffff
    for byte in data:
        value ^= byte
        for _ in range(8):
            value=(value>>1) ^ (0x82f63b78 if value & 1 else 0)
    return value ^ 0xffffffff

class Reader:
    def __init__(self,data): self.data,self.position=data,0
    def take(self,size):
        end=self.position+size
        if size<0 or end>len(self.data): raise ValueError("truncated proxy frame")
        value=self.data[self.position:end]; self.position=end; return value
    def number(self,size): return int.from_bytes(self.take(size),"big",signed=True)
    def unsigned(self):
        value=0
        for shift in range(0,35,7):
            byte=self.take(1)[0]; value |= (byte&127)<<shift
            if byte<128: return value
        raise ValueError("invalid varint in proxy frame")
    def count(self,flexible):
        count=self.unsigned()-1 if flexible else self.number(4)
        if count>len(self.data)-self.position: raise ValueError("unbounded proxy array")
        return max(0,count)
    def tags(self):
        for _ in range(self.unsigned()): self.unsigned(); self.take(self.unsigned())

def batch_headers(records):
    headers=[]; position=0
    while position+61<=len(records):
        size=int.from_bytes(records[position+8:position+12],"big",signed=True)+12
        if size<61 or position+size>len(records): raise ValueError("invalid original broker batch")
        base=int.from_bytes(records[position:position+8],"big",signed=True)
        delta=int.from_bytes(records[position+23:position+27],"big",signed=True)
        headers.append({"base_offset":base,"last_offset":base+delta,"crc":int.from_bytes(records[position+17:position+21],"big"),"size":size})
        position+=size
    if position!=len(records): raise ValueError("partial original broker record set")
    return headers

class ProxyState:
    def __init__(self,root):
        self.root=root; self.case="setup"; self.mode="healthy"; self.injected=False
        self.active=set(); self.events=[]; self.captures={}; self.fetches={}; self.errors=[]; self.serial=0
        self.fetch_topics={}
        self.requests={}
    def response(self,broker,version,payload):
        self.fetches.setdefault(self.case,{}).setdefault(str(broker),0)
        self.fetches[self.case][str(broker)]+=1
        reader=Reader(payload); reader.take(4)
        flexible=version>=12
        if flexible: reader.tags()
        reader.take(4) # throttle time
        if version>=7: reader.take(6) # error code and session id
        output=bytearray(payload)
        for _ in range(reader.count(flexible)):
            if version>=13: topic_token=reader.take(16).hex()
            else: topic_token=reader.take(reader.unsigned()-1 if flexible else reader.number(2)).decode()
            self.fetch_topics.setdefault(self.case,{}).setdefault(str(broker),set()).add(topic_token)
            for _ in range(reader.count(flexible)):
                partition=reader.number(4); error=reader.number(2); high_watermark=reader.number(8)
                if version>=4: reader.take(8)
                if version>=5: reader.take(8)
                if version>=4:
                    for _ in range(reader.count(flexible)):
                        reader.take(16)
                        if flexible: reader.tags()
                if version>=11: reader.take(4)
                size=reader.unsigned()-1 if flexible else reader.number(4)
                start=reader.position; records=reader.take(max(0,size))
                if error==0 and records and MARKER in records:
                    headers=batch_headers(records)
                    key=f"{self.case}:{broker}"
                    if key not in self.captures:
                        self.captures[key]={"broker":broker,"fetch_version":version,"partition":partition,"high_watermark":high_watermark,"records":base64.b64encode(records).decode(),"batches":headers}
                    # A fetch need not be compared until both replicas are
                    # ready. Model persistent divergence, including retries,
                    # until verification advances beyond offset zero.
                    if broker==2 and self.mode!="healthy" and headers[0]["base_offset"]==0:
                        original=records[:headers[0]["size"]]
                        if MARKER not in original: raise ValueError("marker absent in first real batch")
                        changed=bytearray(original)
                        if self.mode=="offset":
                            changed[:8]=(headers[0]["base_offset"]+1).to_bytes(8,"big",signed=True)
                        elif self.mode=="crc":
                            marker=changed.index(MARKER)+len(MARKER)
                            changed[marker]=ord("X")
                            changed[17:21]=crc32c(changed[21:]).to_bytes(4,"big")
                            assert crc32c(original[21:])==headers[0]["crc"]
                            assert crc32c(changed[21:])==int.from_bytes(changed[17:21],"big")
                        elif self.mode=="overflow": changed[:8]=((1<<63)-1).to_bytes(8,"big",signed=True)
                        elif self.mode=="magic": changed[16]=9
                        elif self.mode=="length": changed[8:12]=(-1).to_bytes(4,"big",signed=True)
                        else: raise ValueError("unknown fault mode")
                        output[start:start+len(changed)]=changed
                        if not self.injected:
                            self.events.append({"case":self.case,"mode":self.mode,"broker":broker,"fetch_version":version,"high_watermark":high_watermark,"original_headers":headers,"original_batch":base64.b64encode(original).decode(),"changed_batch":base64.b64encode(changed).decode(),"original_crc":headers[0]["crc"],"changed_crc":int.from_bytes(changed[17:21],"big")})
                        self.injected=True
                if flexible: reader.tags()
            if flexible: reader.tags()
        if flexible: reader.tags()
        if reader.position!=len(payload): raise ValueError("unexpected Fetch response trailer")
        return bytes(output)

async def frame(reader):
    header=await reader.readexactly(4)
    size=int.from_bytes(header,"big",signed=True)
    if not 0<=size<=FRAME_LIMIT: raise ValueError("proxy frame length exceeds limit")
    return await reader.readexactly(size)

async def relay(state,broker,backend,client_reader,client_writer):
    state.serial+=1; identity=state.serial; state.active.add(identity)
    upstream=None; tasks=[]
    try:
        server_reader,upstream=await asyncio.open_connection("127.0.0.1",backend)
        pending={}
        async def requests():
            while True:
                payload=await frame(client_reader)
                api,version,correlation=struct.unpack_from(">hhi",payload)
                counts=state.requests.setdefault(state.case,{}).setdefault(str(broker),{})
                key=f"{api}/v{version}"; counts[key]=counts.get(key,0)+1
                pending[correlation]=(api,version)
                upstream.write(len(payload).to_bytes(4,"big")+payload); await upstream.drain()
        async def responses():
            while True:
                payload=await frame(server_reader)
                correlation=int.from_bytes(payload[:4],"big",signed=True)
                api,version=pending.pop(correlation)
                if api==1: payload=state.response(broker,version,payload)
                client_writer.write(len(payload).to_bytes(4,"big")+payload); await client_writer.drain()
        tasks=[asyncio.create_task(requests()),asyncio.create_task(responses())]
        done,_=await asyncio.wait(tasks,return_when=asyncio.FIRST_COMPLETED)
        for task in done: task.result()
    except (asyncio.IncompleteReadError,ConnectionError): pass
    except Exception as error: state.errors.append({"case":state.case,"broker":broker,"error":repr(error)})
    finally:
        for task in tasks: task.cancel()
        for task in tasks:
            with contextlib.suppress(asyncio.CancelledError,Exception): await task
        for writer in (upstream,client_writer):
            if writer:
                writer.close()
                with contextlib.suppress(Exception): await writer.wait_closed()
        state.active.discard(identity)

async def failure_snapshot(root,label,state,clients,brokers,command):
    """Record the failed deadline before cleanup; never convert it to a pass."""
    def tail(path):
        with path.open("rb") as stream:
            stream.seek(max(0,path.stat().st_size-4096))
            return stream.read(4096).decode(errors="replace")
    case=re.sub(r"[^A-Za-z0-9_.-]","-",state.case)
    path=root/f"failure-{case}.json"
    snapshot={"label":label,"case":state.case,"mode":state.mode,
              "clients":[{"pid":p.pid,"returncode":p.returncode} for p in clients],
              "brokers":[{"pid":p.pid,"returncode":p.returncode} for p in brokers],
              "requests":state.requests.get(state.case,{}),
              "fetch_responses":state.fetches.get(state.case,{}),
              "fault_injected":state.injected,"active_connections":sorted(state.active),
              "proxy_errors":list(state.errors),
              "log_tails":{p.name:tail(p) for p in root.glob("*.log")},
              "broker_endpoints_and_dirs":{p.name:[line for line in p.read_text().splitlines()
                  if line.startswith(("node.id=","listeners=","advertised.listeners=","log.dirs="))]
                  for p in root.glob("node-*.properties")},
              "thread_dumps":[]}
    path.write_text(json.dumps(snapshot,indent=2))
    jcmd=shutil.which("jcmd")
    if jcmd and "official" in state.case:
        for process in clients:
            if process.returncode is not None: continue
            dump=root/f"failure-{case}-{process.pid}-threads.txt"
            try:
                dump.write_text(await command([jcmd,str(process.pid),"Thread.print"],timeout=8))
                snapshot["thread_dumps"].append({"pid":process.pid,"path":dump.name})
            except Exception as error:
                snapshot["thread_dumps"].append({"pid":process.pid,"error":str(error)})
    snapshot["jcmd_available"]=bool(jcmd)
    path.write_text(json.dumps(snapshot,indent=2))
    print(f"Failure snapshot: {path}; requests={snapshot['requests']}; "
          f"fetches={snapshot['fetch_responses']}; injected={state.injected}; "
          f"proxy_errors={state.errors}",flush=True)

async def main(args):
    root=Path(tempfile.mkdtemp(prefix="kafka-replica-faults-")); binary=args.binary.resolve()
    state=ProxyState(root); servers=[]; brokers=[]; broker_logs=[]; clients=[]; used=set(); succeeded=False
    classpath=str(args.kafka_home.resolve()/"libs"/"*")
    def java(klass,*arguments): return ["java","-Xms32m","-Xmx384m","-XX:ActiveProcessorCount=2","-cp",classpath,klass,*map(str,arguments)]
    def port():
        while True:
            with socket.socket() as sock:
                sock.bind(("127.0.0.1",0)); value=sock.getsockname()[1]
            if value not in used: used.add(value); return value
    async def command(arguments,input=None,timeout=30):
        process=await asyncio.create_subprocess_exec(*map(str,arguments),stdin=asyncio.subprocess.PIPE if input is not None else None,stdout=asyncio.subprocess.PIPE,stderr=asyncio.subprocess.PIPE)
        try: output,error=await asyncio.wait_for(process.communicate(input),timeout)
        except BaseException:
            if process.returncode is None: process.kill()
            await process.wait(); raise
        if process.returncode: raise AssertionError(f"command failed: {arguments}\n{output.decode()}\n{error.decode()}")
        return output.decode()
    async def cli(*arguments,input=None,timeout=30): return await command([binary,*arguments],input,timeout)
    async def wait(label,probe,timeout=120):
        deadline=time.monotonic()+timeout; last=""
        while time.monotonic()<deadline:
            if any(p.returncode is not None for p in brokers): raise AssertionError(f"broker exited during {label}")
            try:
                value=await probe()
                if value: return value
            except (AssertionError,asyncio.TimeoutError,ConnectionError) as error: last=str(error)
            await asyncio.sleep(0.2)
        try: await failure_snapshot(root,label,state,clients,brokers,command)
        except Exception as error: print(f"Failure diagnostics could not finish: {error}",flush=True)
        raise AssertionError(f"timeout waiting for {label}: {last}; case={state.case}; evidence={root}")
    async def connections_closed(): return not state.active
    async def stop(process):
        if process.returncode is None:
            process.terminate()
            try: await asyncio.wait_for(process.wait(),20)
            except asyncio.TimeoutError: process.kill(); await process.wait()
    try:
        print("binary sha256:",hashlib.sha256(binary.read_bytes()).hexdigest(),flush=True)
        internal={i:port() for i in (1,2)}; external={i:port() for i in (1,2)}; controller=port(); proxy={}
        for broker in (1,2):
            server=await asyncio.start_server(lambda r,w,b=broker:relay(state,b,external[b],r,w),"127.0.0.1",0)
            servers.append(server); proxy[broker]=server.sockets[0].getsockname()[1]; used.add(proxy[broker])
        bootstrap=",".join(f"127.0.0.1:{proxy[i]}" for i in (1,2))
        for node in (1,2):
            config=root/f"node-{node}.properties"
            listeners=f"INTERNAL://127.0.0.1:{internal[node]},EXTERNAL://127.0.0.1:{external[node]}"+(f",CONTROLLER://127.0.0.1:{controller}" if node==1 else "")
            config.write_text(f"process.roles={'broker,controller' if node==1 else 'broker'}\nnode.id={node}\ncontroller.quorum.voters=1@127.0.0.1:{controller}\ncontroller.listener.names=CONTROLLER\nlisteners={listeners}\nadvertised.listeners=INTERNAL://127.0.0.1:{internal[node]},EXTERNAL://127.0.0.1:{proxy[node]}\nlistener.security.protocol.map=INTERNAL:PLAINTEXT,EXTERNAL:PLAINTEXT,CONTROLLER:PLAINTEXT\ninter.broker.listener.name=INTERNAL\nlog.dirs={root}/data-{node}\noffsets.topic.replication.factor=2\ntransaction.state.log.replication.factor=2\ntransaction.state.log.min.isr=2\nmin.insync.replicas=2\n")
            await cli("storage","format","--config",config,"--cluster-id","MkU3OEVBNTcwNTJENDM2Qk","--release-version","4.3-IV0")
            log=(root/f"broker-{node}.log").open("wb"); broker_logs.append(log)
            brokers.append(await asyncio.create_subprocess_exec(*java("kafka.Kafka",config),stdout=log,stderr=asyncio.subprocess.STDOUT))
        async def ready(): return json.loads(await cli("-b",bootstrap,"--timeout-ms","3000","--output","json","topics","list",timeout=10))["errors"]==[]
        await wait("real brokers",ready)
        await cli("-b",bootstrap,"--timeout-ms","10000","topics","create","--topic",TOPIC,"--replica-assignment","1:2")
        async def replicated():
            text=await cli("-b",bootstrap,"--timeout-ms","3000","--output","json","topics","describe","--topic",TOPIC,timeout=10)
            rows=json.loads(text)["data"]
            return text if rows and sorted(rows[0]["isr"])==[1,2] else False
        (root/"real-rf2-metadata.json").write_text(await wait("RF=2 ISR=2",replicated))
        producer=root/"producer.properties"; producer.write_text("acks=all\ncompression.type=none\nenable.idempotence=false\n")
        for i in range(4):
            (root/f"produce-{i}.txt").write_text(await cli("-b",bootstrap,"-c",producer,"--timeout-ms","10000","produce","--topic",TOPIC,"--sync",input=MARKER+str(i).encode()+b"\n"))
        proof=await cli("-b",bootstrap,"--timeout-ms","10000","consume","--topic",TOPIC,"--from-beginning","--max-messages","4")
        assert all((MARKER+str(i).encode()).decode() in proof for i in range(4)),proof
        (root/"real-consumed-values.txt").write_text(proof)
        await wait("setup connections closed",connections_closed,10)
        disk={}
        for i in (1,2):
            paths=sorted((root/f"data-{i}"/f"{TOPIC}-0").glob("*.log"))
            assert paths,"actual broker data file missing"
            disk[i]=b"".join(path.read_bytes() for path in paths)
        assert disk[1]==disk[2] and all(MARKER+str(i).encode() in disk[1] for i in range(4))
        disk_proof={str(i):{"sha256":hashlib.sha256(data).hexdigest(),"size":len(data)} for i,data in disk.items()}
        (root/"disk-before.json").write_text(json.dumps(disk_proof,indent=2))
        if args.topic_filter_only:
            topics=[TOPIC,"archived-"+TOPIC,"orders"]
            metadata={TOPIC:json.loads((root/"real-rf2-metadata.json").read_text())["data"][0]}
            for topic in topics[1:]:
                await cli("-b",bootstrap,"topics","create","--topic",topic,"--replica-assignment","1:2")
                async def topic_ready(topic=topic):
                    rows=json.loads(await cli("-b",bootstrap,"--output","json","topics","describe","--topic",topic))["data"]
                    return rows[0] if rows and sorted(rows[0]["isr"])==[1,2] else False
                metadata[topic]=await wait(topic+" ISR=2",topic_ready)
                for i in range(4):
                    await cli("-b",bootstrap,"-c",producer,"produce","--topic",topic,"--sync",input=MARKER+str(i).encode()+b"\n")
                consumed=await cli("-b",bootstrap,"consume","--topic",topic,"--partition","0","--from-beginning","--max-messages","4","--timeout-ms","5000")
                assert all((MARKER+str(i).encode()).decode() in consumed for i in range(4)),consumed
                (root/(topic+"-consumed.txt")).write_text(consumed)
            identifiers={base64.b64decode(row["topic_id"]+"==").hex():topic for topic,row in metadata.items()}
            disks={broker:{topic:b"".join(p.read_bytes() for p in sorted((root/f"data-{broker}"/f"{topic}-0").glob("*.log"))) for topic in topics} for broker in (1,2)}
            for topic in topics:
                assert disks[1][topic]==disks[2][topic] and all(MARKER+str(i).encode() in disks[1][topic] for i in range(4))
            results=[]
            cases=[("exact",TOPIC,{TOPIC}), ("union",TOPIC+",orders",{TOPIC,"orders"}),
                   ("quotes","\t \"' "+TOPIC+" , orders '\" \r\n",{TOPIC,"orders"}),
                   ("no-substring","frame-fault",set())]
            for case,pattern,expected in cases:
                for implementation in ("native","official"):
                    await wait("previous selection sockets closed",connections_closed,10)
                    label="selection-"+case+"-"+implementation; state.case=label
                    options=["--broker-list",bootstrap,"--topics-include",pattern,"--time","-2","--report-interval-ms","200","--max-wait-ms","100"]
                    arguments=[str(binary),"replica-verification",*options] if implementation=="native" else java("org.apache.kafka.tools.ReplicaVerificationTool",*options)
                    path=root/(label+".log")
                    with path.open("wb") as log:
                        process=await asyncio.create_subprocess_exec(*arguments,stdout=log,stderr=asyncio.subprocess.STDOUT)
                    clients.append(process)
                    if expected:
                        async def selected_progress():
                            text=path.read_text()
                            return "max lag is 0" in text and "at offset 4" in text and f"among {len(expected)} partitions" in text
                        await wait(label+" verification",selected_progress,30)
                        process.send_signal(signal.SIGINT); code=await asyncio.wait_for(process.wait(),15)
                        assert code in ((0,) if implementation=="native" else (0,130,-signal.SIGINT)),(label,code,path.read_text())
                    else:
                        code=await asyncio.wait_for(process.wait(),15)
                        assert code!=0,(label,code,path.read_text())
                        if implementation=="native": assert "No topics found" in path.read_text(),path.read_text()
                    observed=state.fetch_topics.get(label,{})
                    selected={broker:sorted({identifiers.get(token,token) for token in tokens}) for broker,tokens in observed.items()}
                    if expected: assert set(selected)=={"1","2"} and all(set(value)==expected for value in selected.values()),(label,selected,expected)
                    else: assert not selected,(label,selected)
                    await wait(label+" cleanup",connections_closed,10)
                    results.append({"case":case,"implementation":implementation,"pattern":pattern,"selected_by_broker":selected,"expected":sorted(expected),"exit_code":code})
                    print("PASS",label,sorted(expected),"exit",code,flush=True)
            for capture in state.captures.values():
                raw=base64.b64decode(capture["records"])
                assert any(raw in records for records in disks[capture["broker"]].values())
            (root/"selection-proof.json").write_text(json.dumps({"cases":results,"metadata":metadata,"disk_sha256":{str(b):{t:hashlib.sha256(data).hexdigest() for t,data in values.items()} for b,values in disks.items()}},indent=2))
            assert not state.errors,state.errors
            succeeded=True
            return
        async def verify(implementation,mode):
            await wait("prior client cleanup",connections_closed,10)
            label=implementation+"-"+mode; state.case=label; state.mode=mode; state.injected=False
            options=["--broker-list",bootstrap,"--topics-include","^"+TOPIC+"$","--time","-2","--report-interval-ms","200","--max-wait-ms","100"]
            arguments=[str(binary),"--timeout-ms","5000","replica-verification",*options] if implementation=="native" else java("org.apache.kafka.tools.ReplicaVerificationTool",*options)
            path=root/(label+".log")
            with path.open("wb") as log:
                process=await asyncio.create_subprocess_exec(*arguments,stdout=log,stderr=asyncio.subprocess.STDOUT)
            clients.append(process)
            forced_oracle_cleanup=False
            if mode in ("offset","overflow","magic","length"):
                if implementation=="official" and mode=="offset":
                    async def offset_diagnostic():
                        output=path.read_text()
                        return output if "doesn't match" in output else False
                    await wait("official offset diagnostic",offset_diagnostic,30)
                    try: code=await asyncio.wait_for(process.wait(),3)
                    except asyncio.TimeoutError:
                        # The original tool calls System.exit from a fetcher;
                        # its shutdown hook can then join that same fetcher.
                        jcmd=shutil.which("jcmd")
                        if jcmd:
                            with contextlib.suppress(Exception):
                                (root/"official-offset-threads.txt").write_text(await command([jcmd,str(process.pid),"Thread.print"],timeout=10))
                        forced_oracle_cleanup=True; process.kill(); code=await process.wait()
                else:
                    code=await asyncio.wait_for(process.wait(),45)
                assert code!=0,(label,code,path.read_text())
                if mode=="offset" and not forced_oracle_cleanup: assert code==1,(label,code)
            else:
                async def progressed():
                    if process.returncode is not None: raise AssertionError(f"verifier unexpectedly stopped: {path.read_text()}")
                    output=path.read_text()
                    return output if "max lag is 0" in output and "at offset 4" in output and (mode!="crc" or "unmatched checksum at offset 0" in output) else False
                await wait(label+" progress",progressed,45)
                await asyncio.sleep(0.5)
                assert process.returncode is None,"CRC mismatch must not terminate verification"
                process.send_signal(signal.SIGINT)
                code=await asyncio.wait_for(process.wait(),15)
                assert code in ((0,) if implementation=="native" else (0,130,-signal.SIGINT)),(label,code)
            output=path.read_text(); assert "panicked at" not in output,(label,output)
            if mode=="healthy": assert "unmatched checksum" not in output and "doesn't match" not in output,output
            if mode!="healthy":
                assert state.injected,(label,"no fault was injected")
                event=next(e for e in state.events if e["case"]==label)
                if mode=="offset": assert "doesn't match" in output and "offset 0" in output and "offset 1" in output,output
                if mode=="crc":
                    assert "unmatched checksum at offset 0" in output and str(event["original_crc"]) in output and str(event["changed_crc"]) in output,output
                    assert event["original_crc"]!=event["changed_crc"]
                if mode=="overflow": assert "offset overflow" in output,output
                if mode=="magic": assert "unsupported record batch magic" in output,output
                if mode=="length": assert "invalid record batch length" in output,output
            if implementation=="native": assert "Stopping all fetchers" in output,(label,output)
            await wait(label+" all proxy connections closed",connections_closed,10)
            (root/(label+"-exit.json")).write_text(json.dumps({"exit_code":code,"forced_oracle_cleanup":forced_oracle_cleanup,"proxy_connections_after_exit":len(state.active),"fetch_responses":state.fetches.get(label,{})},indent=2))
            print("PASS",label,"exit",code,"connections",len(state.active),"(original JVM needed bounded cleanup)" if forced_oracle_cleanup else "",flush=True)
        await verify("native","healthy")
        for mode in ("offset","crc"):
            await verify("native",mode); await verify("official",mode)
        for mode in ("overflow","magic","length"): await verify("native",mode)
        for capture in state.captures.values():
            raw=base64.b64decode(capture["records"])
            assert raw in disk[capture["broker"]],"proxy fixture must come from actual on-disk broker data"
        disk_after={}
        for i in (1,2):
            after=b"".join(path.read_bytes() for path in sorted((root/f"data-{i}"/f"{TOPIC}-0").glob("*.log")))
            disk_after[str(i)]={"sha256":hashlib.sha256(after).hexdigest(),"size":len(after)}
            assert hashlib.sha256(after).hexdigest()==disk_proof[str(i)]["sha256"],"wire faults modified broker disk data"
        (root/"disk-after.json").write_text(json.dumps(disk_after,indent=2))
        assert not state.errors,state.errors
        succeeded=True
        print("PASS real RF=2 records, offset/CRC original-tool differential, malformed data and cleanup",flush=True)
    finally:
        for process in clients:
            if process.returncode is None: await stop(process)
        # Shut down the follower first while the combined controller is live.
        for process in reversed(brokers): await stop(process)
        for log in broker_logs: log.close()
        for server in servers: server.close()
        for server in servers: await server.wait_closed()
        await asyncio.sleep(0.1)
        (root/"proxy-evidence.json").write_text(json.dumps({"events":state.events,"captures":state.captures,"requests":state.requests,"fetch_responses":state.fetches,"fetch_topics":{case:{b:sorted(values) for b,values in brokers.items()} for case,brokers in state.fetch_topics.items()},"errors":state.errors,"remaining_connections":len(state.active)},indent=2))
        cleanup={"fixture_passed":succeeded,"all_verifiers_exited":all(p.returncode is not None for p in clients),"all_brokers_exited":all(p.returncode is not None for p in brokers),"proxy_connections":len(state.active),"all_proxy_listeners_closed":all(not server.is_serving() for server in servers)}
        (root/"cleanup.json").write_text(json.dumps(cleanup,indent=2))
        cleaned=cleanup["all_verifiers_exited"] and cleanup["all_brokers_exited"] and cleanup["all_proxy_listeners_closed"] and cleanup["proxy_connections"]==0
        if args.keep or not succeeded or not cleaned: print("evidence directory:",root,flush=True)
        else: shutil.rmtree(root)
        assert cleaned,cleanup

if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--kafka-home",type=Path,required=True)
    parser.add_argument("--binary",type=Path,required=True)
    parser.add_argument("--keep",action="store_true")
    parser.add_argument("--topic-filter-only",action="store_true")
    asyncio.run(main(parser.parse_args()))
