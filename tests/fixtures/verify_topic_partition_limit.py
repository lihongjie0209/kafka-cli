#!/usr/bin/env python3
"""Explicit limit guard versus real official DescribeTopicPartitions pagination."""
import argparse
import base64
import json
from pathlib import Path
import re
from native_broker_fixture import BrokerFixture
from verify_log_dirs import Proxy
from verify_replica_faults import Reader

class Observer(Proxy):
    def __init__(self,backend):
        self.requests=[]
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

def main(args):
    with BrokerFixture(args.binary,args.kafka_home,args.keep) as fixture:
        proxy=Observer(fixture.endpoint); topic="partition-page-proof"
        try:
            fixture.cli("create","-b",fixture.endpoint,"topics","create","--topic",topic,"--partitions","3","--replication-factor","1")
            proxy.case="native-guard"
            code,text=fixture.cli("native-guard","-b",proxy.endpoint,"topics","describe","--topic",topic,"--partition-size-limit-per-response","1",success=False)
            assert code==1 and "requires DescribeTopicPartitions pagination" in text,(code,text)
            proxy.closed(); assert not proxy.requests,proxy.requests
            proxy.case="native-default"
            _,text=fixture.cli("native-default","-b",proxy.endpoint,"--output","json","topics","describe","--topic",topic)
            rows=json.loads(text)["data"]; assert sorted(row["partition"] for row in rows)==[0,1,2],rows
            proxy.closed(); proxy.case="official"
            _,text=fixture.java("official","org.apache.kafka.tools.TopicCommand","--bootstrap-server",proxy.endpoint,"--describe","--topic",topic,"--partition-size-limit-per-response","1")
            assert "PartitionCount: 3" in text,text
            assert sorted(int(p) for p in re.findall(r"Partition:\s+(\d+)",text))==[0,1,2],text
            observed=[r for r in proxy.requests if r["case"]=="official" and r["api"]==75]
            assert len(observed)>=3 and all(r["version"]==0 and r["limit"]==1 for r in observed),observed
            assert observed[0]["cursor"] is None and [r["cursor"]["partition"] for r in observed[1:]]==[1,2],observed
            proxy.closed(); assert not proxy.errors,proxy.errors
            (fixture.root/"proof.json").write_text(json.dumps({"native_guard_exit":code,"native_default_partitions":[0,1,2],"official_pages":observed},indent=2))
            print("PASS explicit native guard before networking; default describe complete; official wire limit 1 and cursor pages",flush=True)
        finally:
            proxy.shutdown(); proxy.server_close(); proxy.thread.join(timeout=5); proxy.closed()
            (fixture.root/"proxy-evidence.json").write_text(json.dumps({"requests":proxy.requests,"errors":proxy.errors,"remaining_connections":len(proxy.active),"listener_closed":proxy.socket.fileno()==-1},indent=2))
            assert not proxy.active and proxy.socket.fileno()==-1

if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary",type=Path,required=True)
    parser.add_argument("--kafka-home",type=Path,required=True)
    parser.add_argument("--keep",action="store_true")
    main(parser.parse_args())
