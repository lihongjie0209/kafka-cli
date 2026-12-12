#!/usr/bin/env python3
"""Real Kafka/native-vs-original DeleteRecords high-watermark sentinel acceptance."""
import argparse
import json
from pathlib import Path
import re
from native_broker_fixture import BrokerFixture

def main(args):
    with BrokerFixture(args.binary,args.kafka_home,args.keep) as fixture:
        proof={}
        def offsets(topic,label):
            values=[]
            for time in ("earliest","latest"):
                _,text=fixture.cli(label+"-"+time,"-b",fixture.endpoint,"--output","json","offsets","--topic",topic,"--time",time)
                rows=[row for row in json.loads(text)["data"] if row["partition"]==0]; assert len(rows)==1 and not rows[0]["error"],text
                values.append(rows[0]["offset"])
            return values
        for mode in ("native","official","alias","native-mixed","official-mixed"):
            topic="delete-highwater-"+mode
            fixture.cli("create-"+mode,"-b",fixture.endpoint,"topics","create","--topic",topic,"--partitions","2" if "mixed" in mode else "1","--replication-factor","1")
            records="".join(json.dumps({"partition":0,"value":"sentinel-proof-"+letter})+"\n" for letter in "abc").encode()
            fixture.cli("produce-"+mode,"-b",fixture.endpoint,"produce","--topic",topic,"--json","--sync",input=records)
            _,consumed=fixture.cli("consume-"+mode,"-b",fixture.endpoint,"consume","--topic",topic,"--partition","0","--from-beginning","--max-messages","3","--timeout-ms","5000")
            assert all("sentinel-proof-"+letter in consumed for letter in "abc"),consumed
            before=offsets(topic,mode+"-before"); assert before==[0,3],before
            partitions=[{"topic":topic,"partition":0,"offset":-1}]
            # Existing empty partition, so this is a real DeleteRecords
            # OFFSET_OUT_OF_RANGE rather than a missing-metadata retry timeout.
            if "mixed" in mode: partitions.append({"topic":topic,"partition":1,"offset":1})
            plan=fixture.root/(mode+".json"); plan.write_text(json.dumps({"version":1,"partitions":partitions}))
            if mode.startswith("official"):
                code,text=fixture.java("delete-"+mode,"org.apache.kafka.tools.DeleteRecordsCommand","--bootstrap-server",fixture.endpoint,"--offset-json-file",plan)
                assert "low_watermark: 3" in text,text
                if "mixed" in mode: assert "error:" in text,text
            else:
                if mode=="native":
                    invalid=fixture.root/"invalid.json"; invalid.write_text(json.dumps({"partitions":[{"topic":topic,"partition":0,"offset":-2}]}))
                    bad,_=fixture.cli("invalid-negative","-b",fixture.endpoint,"delete-records","--offset-json-file",invalid,"--execute",success=False)
                    assert bad!=0
                    fixture.cli("preview","-b",fixture.endpoint,"delete-records","--offset-json-file",plan)
                    assert offsets(topic,"after-preview")==before
                if mode=="alias":
                    alias=fixture.root/"kafka-delete-records.sh"; alias.symlink_to(fixture.binary)
                    code,text=fixture.run("delete-alias",[alias,"--bootstrap-server",fixture.endpoint,"--offset-json-file",plan])
                    assert "LOW_WATERMARK" in text,text
                else:
                    code,text=fixture.cli("delete-"+mode,"-b",fixture.endpoint,"--output","json","delete-records","--offset-json-file",plan,"--execute")
                    rows=json.loads(text)["data"]
                    assert rows[0]["error"] is None,text
                    if "mixed" in mode: assert any(row["error"] for row in rows),text
            after=offsets(topic,mode+"-after"); assert after==[3,3],after
            _,original=fixture.java("original-offsets-"+mode,"org.apache.kafka.tools.GetOffsetShell","--bootstrap-server",fixture.endpoint,"--topic",topic,"--time","-2")
            assert re.search(rf"(?m)^{re.escape(topic)}:0:3$",original),original
            proof[mode]={"before":before,"after":after,"exit_code":code,"mixed_partition_error":"mixed" in mode}
            print("PASS",mode,"highwater 3, earliest 0 -> 3, exit",code,flush=True)
        (fixture.root/"proof.json").write_text(json.dumps(proof,indent=2))
        print("PASS -1 sentinel, native preview and alias, official offsets, mixed-error exit semantics",flush=True)

if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary",type=Path,required=True)
    parser.add_argument("--kafka-home",type=Path,required=True)
    parser.add_argument("--keep",action="store_true")
    main(parser.parse_args())
