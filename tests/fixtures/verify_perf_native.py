#!/usr/bin/env python3
"""Opt-in real broker acceptance for native perf counters and stats snapshots."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import shutil
import socket
import subprocess
import tempfile
import time

def main(args):
    root=Path(tempfile.mkdtemp(prefix="kafka-perf-native-")); broker=None; passed=False
    binary=args.binary.resolve(); home=args.kafka_home.resolve(); used=set()
    logging=root/"log4j2.xml"
    logging.write_text('<Configuration><Appenders><Console name="console"><PatternLayout pattern="%d %p %c %m%n"/></Console></Appenders><Loggers><Root level="info"><AppenderRef ref="console"/></Root></Loggers></Configuration>')
    def port():
        while True:
            with socket.socket() as sock:
                sock.bind(("127.0.0.1",0)); value=sock.getsockname()[1]
            if value not in used: used.add(value); return value
    def java(klass,*options):
        return ["java","-Xms32m","-Xmx384m","-XX:ActiveProcessorCount=2",f"-Dlog4j2.configurationFile={logging}","-cp",str(home/"libs"/"*"),klass,*map(str,options)]
    def run(label,arguments,timeout=45):
        result=subprocess.run(list(map(str,arguments)),stdout=subprocess.PIPE,stderr=subprocess.STDOUT,timeout=timeout)
        text=result.stdout.decode(); (root/(label+".log")).write_text(text)
        assert result.returncode==0,(label,result.returncode,text)
        return text
    def cli(label,*options): return run(label,[binary,*options])
    try:
        endpoint=f"127.0.0.1:{port()}"; controller=port()
        config=root/"server.properties"
        config.write_text(f"process.roles=broker,controller\nnode.id=1\ncontroller.quorum.voters=1@127.0.0.1:{controller}\ncontroller.listener.names=CONTROLLER\nlisteners=PLAINTEXT://{endpoint},CONTROLLER://127.0.0.1:{controller}\nadvertised.listeners=PLAINTEXT://{endpoint}\nlistener.security.protocol.map=PLAINTEXT:PLAINTEXT,CONTROLLER:PLAINTEXT\nlog.dirs={root}/data\noffsets.topic.replication.factor=1\n")
        cli("format","storage","format","--config",config,"--cluster-id","MkU3OEVBNTcwNTJENDM2Qk","--release-version","4.3-IV0")
        with (root/"broker.log").open("wb") as log:
            broker=subprocess.Popen(java("kafka.Kafka",config),stdout=log,stderr=subprocess.STDOUT)
        for attempt in range(90):
            result=subprocess.run([str(binary),"-b",endpoint,"--timeout-ms","1000","topics","list"],stdout=subprocess.PIPE,stderr=subprocess.STDOUT,timeout=10)
            if result.returncode==0: break
            assert broker.poll() is None,"broker stopped"
            time.sleep(0.2)
        else: raise AssertionError("broker readiness timeout")
        for topic in ("perf-native-proof","perf-java-proof"):
            cli("create-"+topic,"-b",endpoint,"topics","create","--topic",topic,"--partitions","1","--replication-factor","1")
        producer=cli("native-producer","-b",endpoint,"producer-perf-test","--topic","perf-native-proof","--num-records","200","--record-size","32","--throughput","100","--print-metrics")
        assert "200 records sent" in producer,producer
        consumer=cli("native-consumer","-b",endpoint,"consumer-perf-test","--topic","perf-native-proof","--num-records","201","--timeout","10000","--print-metrics","--date-format","yyyy-MM-dd'T'HH:mm:ss.SSSXXX 'it''s'")
        assert "records-consumed:client-id=perf-consumer-client: 200" in consumer,consumer
        assert "bytes-consumed:client-id=perf-consumer-client: 6400" in consumer,consumer
        assert "it's" in consumer and "panicked at" not in consumer,consumer
        snapshots={}
        for label,text,direction in [("producer",producer,"produced"),("consumer",consumer,"consumed")]:
            metrics={name:int(value) for name,value in re.findall(r"native-librdkafka\.([^:\n]+):client-id=[^:\n]+: (\d+)",text)}
            assert metrics["requests-sent-total"]>0 and metrics["wire-bytes-received-total"]>0,metrics
            assert 0<metrics[f"messages-{direction}-total"]<=200,metrics
            assert metrics["snapshot-time-seconds"]>0,metrics
            raw={line.split(":client-id=",1)[0].removeprefix("native-librdkafka.raw"):line.rsplit(": ",1)[1]
                 for line in text.splitlines() if line.startswith("native-librdkafka.raw/")}
            assert int(raw["/tx"])==metrics["requests-sent-total"],raw
            assert any(path.startswith("/brokers/") and path.endswith("/tx") for path in raw),raw
            assert any(path.startswith("/topics/") and "/partitions/" in path for path in raw),raw
            if label=="consumer": assert "/cgrp/rebalance_cnt" in raw,raw
            metrics["raw-numeric-field-count"]=len(raw)
            snapshots[label]=metrics
        original_producer=run("official-producer",java("org.apache.kafka.tools.ProducerPerformance","--topic","perf-java-proof","--num-records","200","--record-size","32","--throughput","100","--print-metrics","--command-property",f"bootstrap.servers={endpoint}"))
        assert "200 records sent" in original_producer,original_producer
        original_consumer=run("official-consumer",java("org.apache.kafka.tools.ConsumerPerformance","--bootstrap-server",endpoint,"--topic","perf-java-proof","--num-records","200","--print-metrics","--timeout","10000"))
        assert "consumer-fetch-manager-metrics" in original_consumer,original_consumer
        assert re.search(r"(?m)^consumer-fetch-manager-metrics:records-consumed-total:.*:\s+200(?:\.0+)?\s*$",original_consumer),original_consumer
        assert "Exiting before consuming" not in original_consumer,original_consumer
        assert "producer-metrics" in original_producer,original_producer
        assert "native-librdkafka." not in original_consumer+original_producer
        proof={"binary_sha256":hashlib.sha256(binary.read_bytes()).hexdigest(),"application_records":200,"application_payload_bytes":6400,"native_snapshots":snapshots,"java_metrics_are_distinct":True}
        (root/"proof.json").write_text(json.dumps(proof,indent=2))
        passed=True
        print("PASS real native producer/consumer counts and librdkafka snapshots; official Java metrics remain distinct",flush=True)
    finally:
        if broker is not None and broker.poll() is None:
            broker.terminate()
            try: broker.wait(timeout=20)
            except subprocess.TimeoutExpired: broker.kill(); broker.wait()
        (root/"cleanup.json").write_text(json.dumps({"passed":passed,"broker_exited":broker is None or broker.poll() is not None}))
        if args.keep or not passed: print("evidence directory:",root,flush=True)
        else: shutil.rmtree(root)

if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary",type=Path,required=True)
    parser.add_argument("--kafka-home",type=Path,required=True)
    parser.add_argument("--keep",action="store_true")
    main(parser.parse_args())
