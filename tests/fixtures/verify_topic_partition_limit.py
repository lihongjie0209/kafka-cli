#!/usr/bin/env python3
"""Explicit limit guard versus real official DescribeTopicPartitions pagination."""
import argparse
import base64
import json
import os
from pathlib import Path
import re
import time
from native_broker_fixture import BrokerFixture
from verify_log_dirs import Proxy
from verify_replica_faults import Reader

class Observer(Proxy):
    def __init__(self,backend):
        self.requests=[]; self.responses=[]; self.version_mode="supported"; self.fault="healthy"
        super().__init__(backend)
    def observe_request(self,api,version,payload):
        event={"case":self.case,"api":api,"version":version}
        if api==75:
            reader=Reader(payload); reader.take(8)
            reader.take(max(0,reader.number(2))); reader.tags()
            topics=[]
            for _ in range(reader.count(True)):
                topics.append(reader.take(reader.unsigned()-1).decode()); reader.tags()
            limit=reader.number(4); present=reader.number(1); cursor=None
            if present>=0:
                cursor={"topic":reader.take(reader.unsigned()-1).decode(),"partition":reader.number(4)}
                reader.tags()
            reader.tags(); assert reader.position==len(payload),"unparsed request trailer"
            event.update({"topics":topics,"limit":limit,"cursor":cursor,"payload":base64.b64encode(payload).decode()})
        self.requests.append(event)

    def transform(self,api,version,payload):
        payload=super().transform(api,version,payload)
        if api==18 and self.version_mode!="supported":
            reader=Reader(payload); reader.take(4)
            # Unsupported ApiVersions probes use an older response layout;
            # preserve them so the client's normal version fallback can run.
            if reader.number(2)!=0: return payload
            at=reader.position; flexible=version>=3
            entries=[]
            for _ in range(reader.count(flexible)):
                start=reader.position; key=reader.number(2); minimum=reader.position; reader.take(4)
                if flexible: reader.tags()
                entry=bytearray(payload[start:reader.position])
                if key==75:
                    if self.version_mode=="absent": continue
                    entry[minimum-start:minimum-start+4]=b"\x00\x01\x00\x01"
                entries.append(bytes(entry))
            count=len(entries)+(1 if flexible else 0)
            count_bytes=bytes([count]) if flexible else count.to_bytes(4,"big",signed=True)
            assert not flexible or count<128,"fixture expects a short ApiVersions array"
            return payload[:at]+count_bytes+b"".join(entries)+payload[reader.position:]
        if api!=75: return payload
        reader=Reader(payload); reader.take(4); reader.tags(); reader.take(4); topics_at=reader.position
        topics=[]; error_at=None; partitions_at=None
        for _ in range(reader.count(True)):
            if error_at is None: error_at=reader.position
            error=reader.number(2); name=reader.take(max(0,reader.unsigned()-1)).decode()
            identifier=reader.take(16); internal=reader.number(1)
            if partitions_at is None: partitions_at=reader.position
            partitions=[]
            for _ in range(reader.count(True)):
                p_error=reader.number(2); index=reader.number(4); leader=reader.number(4); reader.take(4)
                replicas=[reader.number(4) for _ in range(reader.count(True))]
                isr=[reader.number(4) for _ in range(reader.count(True))]
                for _ in range(3):
                    for _ in range(reader.count(True)): reader.take(4)
                reader.tags(); partitions.append({"partition":index,"leader":leader,"replicas":replicas,"isr":isr,"error":p_error})
            reader.take(4); reader.tags()
            topics.append({"name":name,"error":error,"topic_id":base64.b64encode(identifier).decode().rstrip("="),"internal":internal,"partitions":partitions})
        cursor_at=reader.position; cursor=None
        if reader.number(1)>=0:
            cursor={"topic":reader.take(reader.unsigned()-1).decode(),"partition":reader.number(4)}; reader.tags()
        reader.tags(); assert reader.position==len(payload),"unparsed partition response trailer"
        changed=payload; previous=[r for r in self.responses if r["case"]==self.case]
        if self.fault=="repeat" and previous:
            first=previous[0]["cursor"]; name=first["topic"].encode()
            changed=payload[:cursor_at]+b"\x01"+bytes([len(name)+1])+name+first["partition"].to_bytes(4,"big",signed=True)+b"\x00\x00"
        elif self.fault=="truncated": changed=payload[:-1]
        elif self.fault=="oversize-array": changed=payload[:topics_at]+b"\xff\xff\xff\xff\x0f"+payload[topics_at+1:]
        elif self.fault=="topic-denied":
            changed=payload[:topics_at]+b"\x02\x00\x1d"+payload[error_at+2:partitions_at]+b"\x01\x80\x00\x00\x00\x00\xff\x00"
        elif self.fault=="slow": time.sleep(0.6)
        self.responses.append({"case":self.case,"version":version,"topics":topics,"cursor":cursor,"original":base64.b64encode(payload).decode(),"changed":base64.b64encode(changed).decode()})
        return changed

def main(args):
    with BrokerFixture(args.binary,args.kafka_home,args.keep) as fixture:
        proxy=Observer(fixture.endpoint); topic="partition-page-proof"; proof=[]
        try:
            for name,count in [(topic,3),(topic+"-other",4),("archived-"+topic,1)]:
                fixture.cli("create-"+name,"-b",fixture.endpoint,"topics","create","--topic",name,"--partitions",str(count),"--replication-factor","1","--config","min.insync.replicas=1")
            pattern=topic+"(?:-other)?"
            def native(label,options,limit=None,fault="healthy",versions="supported",timeout=10000,success=True,empty_path=False):
                proxy.closed(); proxy.case=label; proxy.fault=fault; proxy.version_mode=versions
                arguments=["-b",proxy.endpoint,"--timeout-ms",str(timeout),"--output","json","topics","describe",*options]
                if limit is not None: arguments += ["--partition-size-limit-per-response",str(limit)]
                env={**os.environ,"PATH":""} if empty_path else None
                started=time.monotonic(); code,text=fixture.cli(label,*arguments,success=False,env=env)
                elapsed=time.monotonic()-started
                proxy.closed(); assert "panicked at" not in text,text
                if success:
                    assert code==0,(label,code,text)
                    rows=json.loads(text)["data"]
                    rows.sort(key=lambda row:(row["topic"],row.get("partition",-1)))
                else:
                    assert code in (1,2),(label,code,text); rows=None
                requests=[r for r in proxy.requests if r["case"]==label and r["api"]==75]
                if versions!="supported": assert not requests and "unsupported operation" in text and "DescribeTopicPartitions" in text,(label,text,requests)
                elif limit is not None and requests: assert all(r["version"]==0 and r["limit"]==limit for r in requests),requests
                proof.append({"case":label,"exit_code":code,"elapsed_seconds":elapsed,"partitions":rows,"requests":requests})
                print("PASS",label,"exit",code,"pages",len(requests),flush=True)
                return rows,text,requests,elapsed
            baseline,_,_,_=native("native-default",["--topic",pattern])
            assert len(baseline)==7 and {r["topic"] for r in baseline}=={topic,topic+"-other"}
            for limit in (1,2):
                rows,_,requests,_=native(f"native-limit-{limit}",["--topic",pattern],limit)
                assert rows==baseline,(rows,baseline)
                assert len(requests)==(7+limit-1)//limit,requests
                assert requests[0]["cursor"] is None and all(r["cursor"] is not None for r in requests[1:]),requests
            standalone,_,_,_=native("native-empty-path",["--topic",pattern],1,empty_path=True)
            assert standalone==baseline,standalone
            identifier=next(row["topic_id"] for row in baseline if row["topic"]==topic)
            selected,_,_,_=native("native-topic-id",["--topic-id",identifier,"--topic","["],1)
            assert selected==[row for row in baseline if row["topic"]==topic],selected
            proxy.closed(); proxy.case="native-alias"
            alias=fixture.root/"kafka-topics.sh"; alias.symlink_to(fixture.binary)
            _,alias_text=fixture.run("native-alias",[alias,"--bootstrap-server",proxy.endpoint,"--output","json","--describe","--topic",topic,"--partition-size-limit-per-response","1"])
            assert json.loads(alias_text)["data"]==selected,alias_text
            assert len([r for r in proxy.requests if r["case"]=="native-alias" and r["api"]==75 and r["limit"]==1])==3
            for flag in ("--at-min-isr-partitions","--under-replicated-partitions","--unavailable-partitions","--topics-with-overrides"):
                expected,_,_,_=native("default-"+flag,["--topic",pattern,flag])
                actual,_,_,_=native("paged-"+flag,["--topic",pattern,flag],1)
                assert actual==expected,(flag,actual,expected)
            fixture.cli("set-min-isr","-b",fixture.endpoint,"configs","alter","--topic",topic,"--add-config","min.insync.replicas=2","--execute")
            expected,_,_,_=native("default-under-min-isr",["--topic",pattern,"--under-min-isr-partitions"])
            actual,_,_,_=native("paged-under-min-isr",["--topic",pattern,"--under-min-isr-partitions"],1)
            assert actual==expected and len(actual)==3 and all(row["topic"]==topic for row in actual),(actual,expected)
            rows,_,_,_=native("if-exists",["--topic","missing-pagination-topic","--if-exists"],1)
            assert rows==[],rows
            native("missing-topic",["--topic","missing-pagination-topic"],1,success=False)
            for mode in ("absent","future"):
                native("capability-"+mode,["--topic",topic],1,versions=mode,success=False)
            proxy.version_mode="supported"; proxy.fault="healthy"; proxy.closed(); proxy.case="official"
            _,text=fixture.java("official","org.apache.kafka.tools.TopicCommand","--bootstrap-server",proxy.endpoint,"--describe","--topic",pattern,"--partition-size-limit-per-response","1")
            assert sorted(int(p) for p in re.findall(r"Partition:\s+(\d+)",text))==[0,0,1,1,2,2,3],text
            observed=[r for r in proxy.requests if r["case"]=="official" and r["api"]==75]
            assert len(observed)==7 and all(r["version"]==0 and r["limit"]==1 for r in observed),observed
            for mode in ("repeat","truncated","oversize-array","topic-denied"):
                _,text,requests,_=native("fault-"+mode,["--topic",topic],1,fault=mode,success=False)
                assert requests,(mode,text)
                if mode=="topic-denied": assert "TopicAuthorizationFailed" in text,text
            _,text,requests,elapsed=native("deadline",["--topic",pattern],1,fault="slow",timeout=1500,success=False)
            assert "pagination deadline" in text and requests and elapsed<5,(text,elapsed,requests)
            proxy.closed(); assert not proxy.errors,proxy.errors
            (fixture.root/"proof.json").write_text(json.dumps({"native_cases":proof,"official_pages":observed,"baseline":baseline},indent=2))
            print("PASS complete native/official pagination, actual limits/cursors, selectors/config filters, capability/fault/deadline boundaries",flush=True)
        finally:
            proxy.shutdown(); proxy.server_close(); proxy.thread.join(timeout=5); proxy.closed()
            (fixture.root/"proxy-evidence.json").write_text(json.dumps({"requests":proxy.requests,"responses":proxy.responses,"errors":proxy.errors,"remaining_connections":len(proxy.active),"listener_closed":proxy.socket.fileno()==-1},indent=2))
            assert not proxy.active and proxy.socket.fileno()==-1

    if args.legacy_kafka_home:
        with BrokerFixture(args.binary,args.legacy_kafka_home,args.keep,release_version="3.6-IV2") as fixture:
            proxy=Observer(fixture.endpoint); topic="legacy-pagination-boundary"
            try:
                fixture.cli("create","-b",fixture.endpoint,"topics","create","--topic",topic,"--partitions","3","--replication-factor","1")
                proxy.case="legacy-default"
                _,text=fixture.cli("default","-b",proxy.endpoint,"--output","json","topics","describe","--topic",topic)
                assert sorted(row["partition"] for row in json.loads(text)["data"])==[0,1,2],text
                proxy.closed(); proxy.case="legacy-limit"
                code,text=fixture.cli("limit","-b",proxy.endpoint,"topics","describe","--topic",topic,"--partition-size-limit-per-response","1",success=False)
                assert code==1 and "unsupported operation" in text and "DescribeTopicPartitions v0" in text,(code,text)
                assert not [r for r in proxy.requests if r["case"]=="legacy-limit" and r["api"]==75],proxy.requests
                proxy.closed(); assert not proxy.errors,proxy.errors
                (fixture.root/"legacy-proof.json").write_text(json.dumps({"default_partitions":[0,1,2],"explicit_limit_exit":code,"broker_jars":[p.name for p in fixture.home.glob("libs/kafka_2.13-*.jar")],"requests":proxy.requests},indent=2))
                print("PASS real Kafka 3.6.2 default describe works; explicit pagination is Unsupported with no API75 request",flush=True)
            finally:
                proxy.shutdown(); proxy.server_close(); proxy.thread.join(timeout=5); proxy.closed()
                assert not proxy.active and proxy.socket.fileno()==-1

if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary",type=Path,required=True)
    parser.add_argument("--kafka-home",type=Path,required=True)
    parser.add_argument("--keep",action="store_true")
    parser.add_argument("--legacy-kafka-home",type=Path)
    main(parser.parse_args())
