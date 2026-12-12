#!/usr/bin/env python3
"""Real Kafka directory rows and test-only frame faults, compared with LogDirsCommand."""
import argparse
import base64
import contextlib
import json
from pathlib import Path
import socket
import socketserver
import struct
import threading
import time
from native_broker_fixture import BrokerFixture
from verify_replica_faults import Reader

LIMIT=64*1024*1024
def frame(sock):
    def exact(size):
        data=bytearray()
        while len(data)<size:
            chunk=sock.recv(min(size-len(data),65536))
            if not chunk: raise EOFError()
            data.extend(chunk)
        return bytes(data)
    size=int.from_bytes(exact(4),"big",signed=True)
    if not 0<=size<=LIMIT: raise ValueError("unbounded proxy frame")
    return exact(size)

class Proxy(socketserver.ThreadingTCPServer):
    allow_reuse_address=True
    daemon_threads=True
    def __init__(self,backend):
        self.backend=backend; self.mode="healthy"; self.cap=4; self.case="setup"
        self.events=[]; self.errors=[]; self.active=set(); self.lock=threading.Lock()
        super().__init__(("127.0.0.1",0),Handler)
        self.port=self.server_address[1]; self.endpoint=f"127.0.0.1:{self.port}"
        self.thread=threading.Thread(target=self.serve_forever,daemon=True); self.thread.start()
    def closed(self):
        deadline=time.monotonic()+10
        while time.monotonic()<deadline:
            with self.lock:
                if not self.active: return
            time.sleep(0.05)
        raise AssertionError("proxy client sockets did not close")
    def transform(self,api,version,payload):
        reader=Reader(payload); reader.take(4); out=bytearray(payload)
        if api==18:
            reader.take(2); flexible=version>=3
            for _ in range(reader.count(flexible)):
                key=reader.number(2); reader.take(2); at=reader.position; maximum=reader.number(2)
                if key==35: out[at:at+2]=min(maximum,self.cap).to_bytes(2,"big",signed=True)
                if flexible: reader.tags()
        elif api in (3,60):
            flexible=version>=9 if api==3 else True
            if flexible: reader.tags()
            if api==3:
                if version>=3: reader.take(4)
            else:
                reader.take(6); reader.take(max(0,reader.unsigned()-1))
                if version>=1: reader.take(1)
                reader.take(reader.unsigned()-1); reader.take(4)
            for _ in range(reader.count(flexible)):
                reader.take(4); reader.take(reader.unsigned()-1 if flexible else reader.number(2))
                at=reader.position; reader.take(4); out[at:at+4]=self.port.to_bytes(4,"big",signed=True)
                if api==60 or version>=1: reader.take(max(0,reader.unsigned()-1 if flexible else reader.number(2)))
                if api==60 and version>=2: reader.take(1)
                if flexible: reader.tags()
        elif api==35:
            flexible=version>=2
            if flexible: reader.tags()
            reader.take(4); top=reader.position
            if version>=3: reader.take(2)
            directories=[]
            for _ in range(reader.count(flexible)):
                error_at=reader.position; error=reader.number(2)
                path=reader.take(reader.unsigned()-1 if flexible else reader.number(2)).decode()
                topics=reader.count(flexible); partitions=0
                for _ in range(topics):
                    reader.take(reader.unsigned()-1 if flexible else reader.number(2))
                    for _ in range(reader.count(flexible)):
                        partitions+=1; reader.take(21)
                        if flexible: reader.tags()
                    if flexible: reader.tags()
                if version>=4: reader.take(16)
                if version>=5: reader.take(1)
                if flexible: reader.tags()
                directories.append({"path":path,"error":error,"partitions":partitions})
                if self.mode=="directory-error" and partitions==0: out[error_at:error_at+2]=(56).to_bytes(2,"big",signed=True)
            if flexible: reader.tags()
            assert reader.position==len(payload),"unparsed LogDirs trailer"
            if self.mode=="top-error":
                assert version>=3
                # A valid denied response has no directory results; keeping
                # successful results here would be an inconsistent server frame.
                out=out[:top]+(31).to_bytes(2,"big",signed=True)+b"\x01\x00"
            elif self.mode=="truncated": out=out[:-1]
            self.events.append({"case":self.case,"mode":self.mode,"version":version,"directories":directories,"original":base64.b64encode(payload).decode(),"changed":base64.b64encode(out).decode()})
        return bytes(out)

    def observe_request(self,api,version,payload):
        """Optional test hook; production clients and frames are untouched."""

class Handler(socketserver.BaseRequestHandler):
    def handle(self):
        proxy=self.server; identity=id(self)
        with proxy.lock: proxy.active.add(identity)
        try:
            self.request.settimeout(10)
            host,port=proxy.backend.split(":")
            with socket.create_connection((host,int(port)),timeout=10) as upstream:
                while True:
                    request=frame(self.request); api,version=struct.unpack_from(">hh",request)
                    proxy.observe_request(api,version,request)
                    upstream.sendall(len(request).to_bytes(4,"big")+request)
                    response=frame(upstream)
                    response=proxy.transform(api,version,response)
                    if api==35 and proxy.mode=="drop": return
                    self.request.sendall(len(response).to_bytes(4,"big")+response)
        except (EOFError,ConnectionError,socket.timeout): pass
        except Exception as error: proxy.errors.append({"case":proxy.case,"error":repr(error)})
        finally:
            with proxy.lock: proxy.active.discard(identity)

def main(args):
    with BrokerFixture(args.binary,args.kafka_home,args.keep,log_dirs=2) as fixture:
        proxy=Proxy(fixture.endpoint); results=[]
        properties=fixture.root/"oracle.properties"; properties.write_text("request.timeout.ms=3000\ndefault.api.timeout.ms=5000\n")
        def query(implementation,label,mode="healthy",cap=4):
            proxy.closed(); proxy.case=label; proxy.mode=mode; proxy.cap=cap
            if implementation=="native":
                code,text=fixture.cli(label,"-b",proxy.endpoint,"--timeout-ms","3000","--output","json","log-dirs",success=False)
                value=json.loads(text) if code==0 else None
                rows=value["data"] if value is not None else None
            else:
                code,text=fixture.java(label,"org.apache.kafka.tools.LogDirsCommand","--bootstrap-server",proxy.endpoint,"--describe","--command-config",properties,success=False)
                rows=None
                if code==0:
                    value=json.loads(next(line for line in text.splitlines() if line.startswith("{") and '"brokers"' in line))
                    rows=value["brokers"][0]["logDirs"]
            proxy.closed(); assert "panicked at" not in text,text
            events=[event for event in proxy.events if event["case"]==label]
            assert events and all(event["version"]==cap for event in events),(label,events)
            if mode in ("top-error","truncated","drop"):
                assert code!=0,(label,text)
                if mode=="top-error": assert "ClusterAuthorization" in text,text
            else:
                assert code==0 and len(rows)==2,(label,code,text)
                paths={row["log_dir"] if implementation=="native" else row["logDir"] for row in rows}
                assert paths=={str(p) for p in fixture.directories},(label,paths)
                if mode=="directory-error":
                    failed=[row for row in rows if row["error"]]
                    assert len(failed)==1,(label,rows)
                    assert "KafkaStorageException" in failed[0]["error"],failed
                    if implementation=="native": assert failed[0]["partition"] is None and failed[0]["topic"] is None,failed
                    else: assert failed[0]["partitions"]==[],failed
                if implementation=="native":
                    assert all(row["total_bytes"]>0 for row in rows) if cap>=4 else all(row["total_bytes"]==-1 for row in rows)
            results.append({"case":label,"implementation":implementation,"mode":mode,"version":cap,"exit_code":code,"rows":rows})
            print("PASS",label,"version",cap,"exit",code,flush=True)
            return rows
        try:
            for implementation in ("native","official"):
                rows=query(implementation,"empty-"+implementation)
                if implementation=="native": assert all(row["partition"] is None for row in rows)
                else: assert all(row["partitions"]==[] for row in rows)
            fixture.cli("create","-b",fixture.endpoint,"topics","create","--topic","directory-data-proof","--partitions","1","--replication-factor","1")
            fixture.cli("produce","-b",fixture.endpoint,"produce","--topic","directory-data-proof","--sync",input=b"directory-physical-proof\n")
            paths=list(fixture.root.glob("data-*/directory-data-proof-0/*.log"))
            assert len(paths)==1 and b"directory-physical-proof" in paths[0].read_bytes(),paths
            for implementation in ("native","official"): query(implementation,"populated-"+implementation)
            for cap in (1,2,3,4):
                for implementation in ("native","official"): query(implementation,f"directory-error-v{cap}-"+implementation,"directory-error",cap)
            for implementation in ("native","official"): query(implementation,"top-error-"+implementation,"top-error")
            query("native","truncated-native","truncated")
            query("native","drop-native","drop")
            assert not proxy.errors,proxy.errors
            (fixture.root/"proof.json").write_text(json.dumps(results,indent=2))
            print("PASS real empty/populated directories, v1-v4 error differential, top/decode/transport failures",flush=True)
        finally:
            proxy.shutdown(); proxy.server_close(); proxy.thread.join(timeout=5); proxy.closed()
            (fixture.root/"proxy-evidence.json").write_text(json.dumps({"events":proxy.events,"errors":proxy.errors,"remaining_connections":len(proxy.active),"listener_closed":proxy.socket.fileno()==-1},indent=2))
            assert not proxy.active and proxy.socket.fileno()==-1

if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary",type=Path,required=True)
    parser.add_argument("--kafka-home",type=Path,required=True)
    parser.add_argument("--keep",action="store_true")
    main(parser.parse_args())
