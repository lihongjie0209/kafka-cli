#!/usr/bin/env python3
"""Real ShareFetch MaxBytes and SO_RCVBUF differential; strace is test-only."""
import argparse
import json
from pathlib import Path
import re
import time
from native_broker_fixture import BrokerFixture
from verify_log_dirs import Proxy
from verify_replica_faults import Reader

class ShareProxy(Proxy):
    def __init__(self,backend):
        self.fetches=[]
        super().__init__(backend)
    def observe_request(self,api,version,payload):
        if api!=78: return
        reader=Reader(payload); reader.take(8)
        reader.take(max(0,reader.number(2))); reader.tags()
        reader.take(max(0,reader.unsigned()-1)); reader.take(max(0,reader.unsigned()-1))
        epoch=reader.number(4); reader.take(8); maximum=reader.number(4)
        self.fetches.append({"case":self.case,"version":version,"session_epoch":epoch,"max_bytes":maximum})
    def transform(self,api,version,payload):
        if api!=10: return super().transform(api,version,payload)
        reader=Reader(payload); reader.take(4); flexible=version>=3; output=bytearray(payload)
        if flexible: reader.tags()
        if version>=1: reader.take(4)
        if version>=4:
            for _ in range(reader.count(True)):
                reader.take(reader.unsigned()-1); reader.take(4)
                reader.take(reader.unsigned()-1); at=reader.position; reader.take(4)
                output[at:at+4]=self.port.to_bytes(4,"big",signed=True)
                reader.take(2); reader.take(max(0,reader.unsigned()-1)); reader.tags()
            reader.tags()
        else:
            reader.take(2)
            if version>=1: reader.take(max(0,reader.unsigned()-1 if flexible else reader.number(2)))
            reader.take(4); reader.take(reader.unsigned()-1 if flexible else reader.number(2))
            at=reader.position; reader.take(4); output[at:at+4]=self.port.to_bytes(4,"big",signed=True)
            if flexible: reader.tags()
        assert reader.position==len(payload),"unparsed coordinator response"
        return bytes(output)

def main(args):
    extra="offsets.topic.num.partitions=1\nshare.coordinator.state.topic.replication.factor=1\nshare.coordinator.state.topic.min.isr=1\n"
    with BrokerFixture(args.binary,args.kafka_home,args.keep,extra_properties=extra) as fixture:
        topic="share-perf-wire-proof"; proxy=ShareProxy(fixture.endpoint); proof=[]
        properties=fixture.root/"consumer.properties"
        properties.write_text("fetch.max.bytes=13579\nreceive.buffer.bytes=24680\nmax.poll.records=20\n")
        try:
            fixture.cli("create","-b",fixture.endpoint,"topics","create","--topic",topic,"--partitions","1","--replication-factor","1")
            records="".join("share-buffer-proof-"+str(i)+"\n" for i in range(20)).encode()
            fixture.cli("produce","-b",fixture.endpoint,"produce","--topic",topic,"--sync",input=records)
            physical=list(fixture.root.glob(f"data-*/{topic}-0/*.log"))
            assert physical and all(b"share-buffer-proof-"+str(i).encode() in b"".join(p.read_bytes() for p in physical) for i in range(20))
            # Initialize coordinator topics before measuring any configuration
            # case, just as the existing Share completion fixture does.
            for attempt in range(20):
                code,error=fixture.cli(f"warmup-{attempt}","-b",fixture.endpoint,"verifiable-share-consumer","--topic",topic,"--group-id","share-options-warmup","--max-messages","0",success=False)
                if code==0: break
                time.sleep(0.5)
            else: raise AssertionError("Share coordinator warmup failed: "+error)
            for index,(fetch,buffer,defaults) in enumerate([(4096,32768,False),(8192,65536,False),(1048576,2097152,True)]):
                for implementation in ("native","official"):
                    label=f"{implementation}-{index}"; group="share-buffer-"+label
                    fixture.cli("group-"+label,"-b",fixture.endpoint,"configs","alter","--group",group,"--add-config","share.auto.offset.reset=earliest","--execute")
                    proxy.closed(); proxy.case=label
                    options=["--topic",topic,"--group",group,"--num-records","20","--timeout","10000"]
                    if not defaults: options += ["--fetch-size",str(fetch),"--socket-buffer-size",str(buffer)]
                    # Both flags (including defaults) must override both file
                    # values and --command-property, as the original does.
                    options += ["--command-property","fetch.max.bytes=12345","--command-property","receive.buffer.bytes=54321"]
                    command=[fixture.binary,"-b",proxy.endpoint,"-c",properties,"share-consumer-perf-test",*options] if implementation=="native" else fixture.java_args("org.apache.kafka.tools.ShareConsumerPerformance","--bootstrap-server",proxy.endpoint,"--command-config",properties,*options)
                    trace=fixture.root/(label+"-setsockopt.txt")
                    code,text=fixture.run(label,[args.strace,"-f","-e","trace=setsockopt","-o",trace,*command],timeout=60)
                    assert "timeout (" not in text.lower() and "panicked at" not in text,text
                    counts=[]
                    for line in text.splitlines():
                        fields=[part.strip() for part in line.split(",")]
                        if len(fields)==7 and re.match(r"^\d{4}-\d{2}-\d{2}",fields[0]):
                            counts.append(int(fields[5]))
                    assert counts and counts[-1]==20,(label,text)
                    observed=[f for f in proxy.fetches if f["case"]==label and f["session_epoch"]>=0]
                    assert observed and all(f["max_bytes"]==fetch for f in observed),(label,observed)
                    requests=[int(value) for value in re.findall(r"SO_RCVBUF,\s*\[(\d+)\].*?= 0",trace.read_text())]
                    assert buffer in requests,(label,requests,trace.read_text())
                    proxy.closed()
                    proof.append({"case":label,"implementation":implementation,"default_flags":defaults,"fetch_max_bytes":fetch,"successful_recv_buffer_requests":requests,"records":counts[-1],"exit_code":code,"fetches":observed})
                    print("PASS",label,"records 20 ShareFetch.MaxBytes",fetch,"SO_RCVBUF",buffer,flush=True)
            assert not proxy.errors,proxy.errors
            (fixture.root/"proof.json").write_text(json.dumps(proof,indent=2))
            print("PASS real Share perf option values and default/property precedence, native vs official",flush=True)
        finally:
            proxy.shutdown(); proxy.server_close(); proxy.thread.join(timeout=5); proxy.closed()
            (fixture.root/"proxy-evidence.json").write_text(json.dumps({"fetches":proxy.fetches,"errors":proxy.errors,"remaining_connections":len(proxy.active),"listener_closed":proxy.socket.fileno()==-1},indent=2))
            assert not proxy.active and proxy.socket.fileno()==-1

if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary",type=Path,required=True)
    parser.add_argument("--kafka-home",type=Path,required=True)
    parser.add_argument("--strace",type=Path,required=True)
    parser.add_argument("--keep",action="store_true")
    main(parser.parse_args())
