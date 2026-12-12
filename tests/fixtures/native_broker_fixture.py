"""Test-only real Kafka JVM lifecycle; never imported by the Rust executable."""
import hashlib
import json
from pathlib import Path
import shutil
import socket
import subprocess
import tempfile
import time

class BrokerFixture:
    def __init__(self,binary,kafka_home,keep=False,log_dirs=1,extra_properties="",release_version="4.3-IV0"):
        self.binary=Path(binary).resolve(); self.home=Path(kafka_home).resolve()
        self.root=Path(tempfile.mkdtemp(prefix="kafka-native-operations-"))
        self.keep=keep; self.log_dirs=log_dirs; self.broker=None; self.used=set(); self.passed=False
        self.extra_properties=extra_properties
        self.release_version=release_version
    def port(self):
        while True:
            with socket.socket() as sock:
                sock.bind(("127.0.0.1",0)); value=sock.getsockname()[1]
            if value not in self.used: self.used.add(value); return value
    def java_args(self,klass,*args):
        return ["java","-Xms32m","-Xmx384m","-XX:ActiveProcessorCount=2",f"-Dlog4j2.configurationFile={self.root/'log4j2.xml'}","-cp",str(self.home/"libs"/"*"),klass,*map(str,args)]
    def run(self,label,args,input=None,success=True,timeout=45,env=None):
        result=subprocess.run(list(map(str,args)),input=input,stdout=subprocess.PIPE,stderr=subprocess.STDOUT,timeout=timeout,env=env)
        text=result.stdout.decode(); (self.root/(label+".log")).write_text(text)
        if success: assert result.returncode==0,(label,result.returncode,text)
        return result.returncode,text
    def cli(self,label,*args,**kwargs): return self.run(label,[self.binary,*args],**kwargs)
    def java(self,label,klass,*args,**kwargs): return self.run(label,self.java_args(klass,*args),**kwargs)
    def __enter__(self):
        try:
            (self.root/"log4j2.xml").write_text('<Configuration><Appenders><Console name="console"><PatternLayout pattern="%d %p %c %m%n"/></Console></Appenders><Loggers><Root level="warn"><AppenderRef ref="console"/></Root></Loggers></Configuration>')
            self.endpoint=f"127.0.0.1:{self.port()}"; controller=self.port()
            self.directories=[self.root/f"data-{i}" for i in range(self.log_dirs)]
            config=self.root/"server.properties"
            config.write_text(f"process.roles=broker,controller\nnode.id=1\ncontroller.quorum.voters=1@127.0.0.1:{controller}\ncontroller.listener.names=CONTROLLER\nlisteners=PLAINTEXT://{self.endpoint},CONTROLLER://127.0.0.1:{controller}\nadvertised.listeners=PLAINTEXT://{self.endpoint}\nlistener.security.protocol.map=PLAINTEXT:PLAINTEXT,CONTROLLER:PLAINTEXT\nlog.dirs={','.join(map(str,self.directories))}\noffsets.topic.replication.factor=1\n"+self.extra_properties)
            self.cli("format","storage","format","--config",config,"--cluster-id","MkU3OEVBNTcwNTJENDM2Qk","--release-version",self.release_version)
            with (self.root/"broker.log").open("wb") as log:
                self.broker=subprocess.Popen(self.java_args("kafka.Kafka",config),stdout=log,stderr=subprocess.STDOUT)
            deadline=time.monotonic()+90
            while time.monotonic()<deadline:
                code,_=self.cli("ready","-b",self.endpoint,"--timeout-ms","1000","topics","list",success=False,timeout=10)
                if code==0: break
                assert self.broker.poll() is None,"broker stopped"
                time.sleep(0.2)
            else: raise AssertionError("broker readiness timeout")
            (self.root/"binary-sha256.txt").write_text(hashlib.sha256(self.binary.read_bytes()).hexdigest()+"\n")
            return self
        except BaseException:
            self.close(); raise
    def close(self):
        forced=False
        if self.broker is not None and self.broker.poll() is None:
            self.broker.terminate()
            try: self.broker.wait(timeout=20)
            except subprocess.TimeoutExpired: forced=True; self.broker.kill(); self.broker.wait()
        (self.root/"cleanup.json").write_text(json.dumps({"passed":self.passed,"broker_exited":self.broker is None or self.broker.poll() is not None,"forced_cleanup":forced}))
        if self.keep or not self.passed: print("evidence directory:",self.root,flush=True)
        else: shutil.rmtree(self.root)
    def __exit__(self,kind,value,traceback):
        self.passed=kind is None
        self.close()
