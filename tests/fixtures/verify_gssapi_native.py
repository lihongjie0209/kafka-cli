#!/usr/bin/env python3
"""Owned MIT 1.22.3 KDC + Kafka 4.4 GSSAPI fixture; no product JVM helper.

Test-only MIT tools and Java oracle are supplied explicitly. Production clients
receive explicit keytab/principal/service keys; only immutable realm discovery
uses a child-specific KRB5_CONFIG. Never set credential-selector environment.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import secrets
import signal
import socket
import subprocess
import tempfile
import time
import sys


def port():
    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        return listener.getsockname()[1]


def digest(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def write(path, text):
    path.write_text(text)
    path.chmod(0o600)


def tool(prefix, name):
    for relative in ("sbin", "bin"):
        candidate = prefix / relative / name
        if candidate.is_file() and os.access(candidate, os.X_OK):
            return str(candidate)
    raise RuntimeError("supplied MIT prefix lacks required test tool: " + name)


def category(output):
    lowered = output.lower()
    if any(word in lowered for word in ("authorization", "not authorized", "topic_authorization")):
        return "authorization"
    if any(word in lowered for word in ("kerberos", "gss", "sasl", "keytab", "credential")):
        return "authentication"
    return "other"


def parse_args(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--kafka-home", type=Path, required=True)
    parser.add_argument("--mit-prefix", type=Path, required=True)
    parser.add_argument("--java", default="java")
    parser.add_argument("--credential-probe", type=Path, help="optional same-module test-only acquisition diagnostic")
    parser.add_argument("--full-routes", action="store_true", help="also require native producer/consumer and krafka ApiVersions")
    parser.add_argument("--file-cache-only", action="store_true", help="finite FILE-cache readback after initial full acceptance")
    parser.add_argument("--generation-isolation-only", action="store_true", help="finite real reacquisition/lease/identity scenarios")
    parser.add_argument("--sdk-probe", type=Path, help="precompiled native-gssapi test executable")
    parser.add_argument("--sdk-lifecycle-only", action="store_true", help="real same-process NativeClient identity lifecycle")
    parser.add_argument("--renew-cache-only", action="store_true", help="finite opt-in renewable/KDC-denied/expired cache cases")
    parser.add_argument("--slow-kdc-only", action="store_true", help="finite real blocking KDC budget/cancel cases")
    parser.add_argument("--prepare-only", action="store_true", help="write assets only; NOT login acceptance")
    parser.add_argument("--runner", nargs=argparse.REMAINDER, default=[],
                        help="last option: literal argv prefix for CLI/credential/SDK probes only; retains bare --")
    # argparse treats a bare -- specially even inside REMAINDER. Split at the
    # explicit final option boundary first so every runner token stays literal.
    tokens = list(sys.argv[1:] if argv is None else argv)
    if "--runner" in tokens:
        boundary = tokens.index("--runner")
        args = parser.parse_args(tokens[:boundary])
        args.runner = tokens[boundary + 1:]
        if not args.runner:
            parser.error("--runner requires an executable argv prefix")
    else:
        args = parser.parse_args(tokens)
    if sum([args.file_cache_only, args.generation_isolation_only, args.sdk_lifecycle_only, args.renew_cache_only, args.slow_kdc_only, args.full_routes]) > 1:
        parser.error("select one fixture phase")
    if (args.file_cache_only or args.generation_isolation_only or args.renew_cache_only or args.slow_kdc_only) and not args.credential_probe:
        parser.error("credential ownership phases require --credential-probe")
    if args.sdk_lifecycle_only and not args.sdk_probe:
        parser.error("--sdk-lifecycle-only requires --sdk-probe")
    for name in ("binary", "credential_probe", "sdk_probe"):
        value = getattr(args, name)
        if value is not None:
            setattr(args, name, value.resolve())
    return args


def runner_command(command, runner, targets):
    """Prefix only explicitly selected target executables; never shell-split."""
    argv = list(map(str, command))
    return list(runner) + argv if argv and argv[0] in targets else argv


def main():
    args = parse_args()
    root = Path(tempfile.mkdtemp(prefix="kafka-native-gssapi-"))
    root.chmod(0o700)
    realm = "CLI.GSS.TEST"
    ports = []
    while len(ports) != 4:
        candidate = port()
        if candidate not in ports:
            ports.append(candidate)
    kdc_port, plain, controller, sasl = ports
    env = os.environ.copy()
    # Prevent caller's selectors/proxy KDC from changing fixture identities.
    for name in ("KRB5CCNAME", "KRB5_CLIENT_KTNAME", "KRB5_KTNAME", "KRB5_TRACE", "KRB5_KDC_PROFILE"):
        env.pop(name, None)
    env["KRB5_CONFIG"] = str(root / "krb5.conf")
    env["KRB5_KDC_PROFILE"] = str(root / "kdc.conf")
    credential_lifetimes = " ticket_lifetime = 20s\n renew_lifetime = 2m\n" if args.renew_cache_only else ""
    write(root / "krb5.conf", f"""[libdefaults]
 default_realm = {realm}
 dns_lookup_realm = false
 dns_lookup_kdc = false
 rdns = false
 dns_canonicalize_hostname = false
 qualify_shortname = ""
 udp_preference_limit = 1
 default_ccache_name = MEMORY:fixture-unused-default
{credential_lifetimes}\
[realms]
 {realm} = {{
  kdc = 127.0.0.1:{kdc_port}
 }}
[logging]
 kdc = FILE:{root / 'kdc-events.log'}
""")
    write(root / "kdc.conf", f"""[kdcdefaults]
 kdc_listen = 127.0.0.1:{kdc_port}
 kdc_tcp_listen = 127.0.0.1:{kdc_port}
[realms]
 {realm} = {{
  database_name = {root / 'principal'}
  key_stash_file = {root / 'stash'}
  acl_file = {root / 'kadm5.acl'}
  max_life = 1h
  max_renewable_life = 2h
 }}
""")
    write(root / "kadm5.acl", "")
    write(root / "server.properties", f"""process.roles=broker,controller
node.id=1
controller.quorum.voters=1@127.0.0.1:{controller}
controller.listener.names=CONTROLLER
inter.broker.listener.name=PLAINTEXT
listeners=PLAINTEXT://127.0.0.1:{plain},CONTROLLER://127.0.0.1:{controller},GSS://127.0.0.1:{sasl}
advertised.listeners=PLAINTEXT://127.0.0.1:{plain},GSS://localhost:{sasl}
listener.security.protocol.map=PLAINTEXT:PLAINTEXT,CONTROLLER:PLAINTEXT,GSS:SASL_PLAINTEXT
log.dirs={root / 'data'}
num.network.threads=2
num.io.threads=2
offsets.topic.replication.factor=1
transaction.state.log.replication.factor=1
transaction.state.log.min.isr=1
group.initial.rebalance.delay.ms=0
sasl.enabled.mechanisms=GSSAPI
sasl.kerberos.service.name=kafka
listener.name.gss.gssapi.sasl.jaas.config=com.sun.security.auth.module.Krb5LoginModule required useKeyTab=true storeKey=true doNotPrompt=true isInitiator=false keyTab="{root / 'broker.keytab'}" principal="kafka/localhost@{realm}";
authorizer.class.name=org.apache.kafka.metadata.authorizer.StandardAuthorizer
super.users=User:ANONYMOUS;User:kafka
allow.everyone.if.no.acl.found=false
""")
    for identity in ("alice", "bob"):
        native = f"""security.protocol=SASL_PLAINTEXT
sasl.mechanism=GSSAPI
sasl.kerberos.principal={identity}@{realm}
sasl.kerberos.keytab={root / (identity + '.keytab')}
sasl.kerberos.service.name=kafka
sasl.kerberos.kinit.cmd=
"""
        write(root / (identity + "-native.properties"), native)
        write(root / (identity + "-java.properties"), f"""security.protocol=SASL_PLAINTEXT
sasl.mechanism=GSSAPI
sasl.kerberos.service.name=kafka
request.timeout.ms=5000
default.api.timeout.ms=10000
sasl.jaas.config=com.sun.security.auth.module.Krb5LoginModule required useKeyTab=true storeKey=true doNotPrompt=true useTicketCache=false keyTab="{root / (identity + '.keytab')}" principal="{identity}@{realm}";
""")
    native = (root / "alice-native.properties").read_text()
    write(root / "wrong-key-native.properties", native.replace("alice.keytab", "bob.keytab"))
    write(root / "wrong-service-native.properties", native.replace("service.name=kafka", "service.name=missing-service"))
    marker = root / "forbidden-kinit-executed"
    write(root / "forbidden-kinit-native.properties", native.replace("sasl.kerberos.kinit.cmd=", "sasl.kerberos.kinit.cmd=touch " + str(marker)))
    summary = {"status": "prepared", "login_verified": False, "cases": [], "cleanup": [], "failures": []}
    summary["full_routes_requested"] = args.full_routes
    print("GSS fixture assets: " + str(root), flush=True)
    if args.prepare_only:
        write(root / "summary.json", json.dumps(summary, indent=2))
        return

    tools = {name: tool(args.mit_prefix.resolve(), name) for name in ("kdb5_util", "kadmin.local", "krb5kdc")}
    if not (args.kafka_home / "libs").is_dir():
        raise RuntimeError("Kafka distribution lacks libs")
    binary = args.binary.resolve()
    target_executables = {str(path.resolve()) for path in (args.binary, args.credential_probe, args.sdk_probe) if path is not None}
    summary["binary_sha256"] = digest(binary)
    processes = []
    password = secrets.token_urlsafe(32)

    def run(label, command, expected=True, input_data=None, timeout=35, stdout_only=False, defer=False, extra_env=None):
        try:
            result = subprocess.run(runner_command(command, args.runner, target_executables), input=input_data, env=env | (extra_env or {}),
                                    stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=timeout)
        except subprocess.TimeoutExpired:
            summary["failures"].append(label + "-timeout")
            summary["status"] = "failed"
            write(root / (label + ".log"), "bounded subprocess timeout; partial diagnostics withheld\n")
            raise AssertionError(label + " subprocess deadline exceeded") from None
        stdout = result.stdout.decode(errors="replace")
        output = stdout + result.stderr.decode(errors="replace")
        if password in output:
            raise RuntimeError("private diagnostic blocked")
        write(root / (label + ".log"), output)
        summary["cases"].append({"name": label, "exit": result.returncode,
                                 "category": "success" if expected and result.returncode == 0 else category(output)})
        if (result.returncode == 0) != expected:
            summary["failures"].append(label)
            if not defer:
                raise AssertionError(label + " unexpected exit; inspect private evidence")
        return stdout if stdout_only else output

    def java(klass, *tail):
        return [args.java, "-Xms64m", "-Xmx384m", "-XX:ActiveProcessorCount=2",
                "-Djava.security.krb5.conf=" + str(root / "krb5.conf"),
                "-Dlog4j2.configurationFile=" + str(args.kafka_home.resolve() / "config" / "log4j2.yaml"),
                "-Dkafka.logs.dir=" + str(root / "logs"),
                "-cp", str(args.kafka_home.resolve() / "libs" / "*"), klass, *tail]

    def launch(label, command):
        with (root / (label + ".log")).open("wb") as log:
            os.chmod(log.name, 0o600)
            process = subprocess.Popen(command, env=env, stdout=log, stderr=subprocess.STDOUT,
                                       start_new_session=True)
        processes.append((label, process))
        return process

    def native_case(label, config, expected=True):
        output = run(label, [binary, "--output", "json", "-b", f"localhost:{sasl}", "--timeout-ms", "8000",
                           "--command-config", root / config, "topics", "describe", "--topic", "gss-owned-topic"], expected, stdout_only=expected)
        if expected:
            envelope = json.loads(output)
            rows = envelope["data"]
            if envelope.get("errors") or len(rows) != 1:
                raise AssertionError(label + " must contain one successful partition")
            row = rows[0]
            if (row["topic"], row["partition"], row["leader"], row["replicas"], row["isr"]) != ("gss-owned-topic", 0, 1, [1], [1]):
                raise AssertionError(label + " unexpected partition readback")
        return output

    try:
        run("kdc-create", [tools["kdb5_util"], "-r", realm, "create", "-s"],
            input_data=(password + "\n" + password + "\n").encode())
        for name, filename in (("alice", "alice"), ("bob", "bob"), ("kafka/localhost", "broker")):
            principal = name + "@" + realm
            run(filename + "-principal", [tools["kadmin.local"], "-r", realm, "-q", "addprinc -randkey " + principal])
            run(filename + "-keytab", [tools["kadmin.local"], "-r", realm, "-q",
                f"ktadd -norandkey -k {root / (filename + '.keytab')} {principal}"])
            (root / (filename + ".keytab")).chmod(0o600)
        kdc = launch("kdc", [tools["krb5kdc"], "-n", "-r", realm, "-P", str(root / "kdc.pid")])
        until = time.monotonic() + 10
        while True:
            if kdc.poll() is not None:
                raise RuntimeError("owned KDC exited before ready")
            try:
                with socket.create_connection(("127.0.0.1", kdc_port), timeout=0.2):
                    break
            except OSError:
                if time.monotonic() >= until:
                    raise RuntimeError("owned KDC readiness deadline") from None
                time.sleep(0.1)
        run("format", java("kafka.tools.StorageTool", "format", "--config", str(root / "server.properties"),
                           "--cluster-id", "MkU3OEVBNTcwNTJENDM2Qk", "--release-version", "4.4-IV0"))
        broker = launch("broker", java("kafka.Kafka", str(root / "server.properties")))
        until = time.monotonic() + 90
        while True:
            if broker.poll() is not None:
                raise RuntimeError("owned broker exited before ready")
            ready = subprocess.run(runner_command([binary, "-b", f"127.0.0.1:{plain}", "--timeout-ms", "1000", "topics", "list"], args.runner, target_executables),
                                   env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            if ready.returncode == 0:
                break
            if time.monotonic() >= until:
                raise RuntimeError("owned broker readiness deadline")
            time.sleep(0.2)
        run("topic-create", java("org.apache.kafka.tools.TopicCommand", "--bootstrap-server", f"127.0.0.1:{plain}",
                                "--create", "--topic", "gss-owned-topic", "--partitions", "1", "--replication-factor", "1"))
        run("acl-create", java("org.apache.kafka.tools.AclCommand", "--bootstrap-server", f"127.0.0.1:{plain}",
                              "--add", "--allow-principal", "User:alice", "--operation", "Describe",
                              "--operation", "DescribeConfigs", "--topic", "gss-owned-topic"))
        if args.slow_kdc_only:
            from gssapi_slow_phase import run_phase
            results = run_phase(root, kdc_port, args.credential_probe.resolve(), run)
            summary.update(status="passed", phase="slow-kdc", slow_kdc=results)
            return
        if args.renew_cache_only:
            from gssapi_renew_phase import run_phase
            run("acl-renew-cluster", java("org.apache.kafka.tools.AclCommand", "--bootstrap-server", f"127.0.0.1:{plain}",
                                         "--add", "--allow-principal", "User:alice", "--operation", "Describe", "--cluster"))
            def protocol_case(label, config):
                value = json.loads(run(label, [binary, "--output", "json", "-b", f"localhost:{sasl}", "--timeout-ms", "8000",
                                              "--command-config", root / config, "api-versions"], stdout_only=True))
                if value.get("errors") or not any(row.get("broker") == 1 and row.get("api_key") == 36 for row in value["data"]):
                    raise AssertionError("renewed protocol request lacks actual broker readback")
            details = run_phase(root, realm, tools, args.credential_probe.resolve(), run, native_case, protocol_case)
            summary.update(status="passed", login_verified=True, phase="renew-cache", renewal=details)
            return
        if args.file_cache_only:
            run("acl-file-cluster", java("org.apache.kafka.tools.AclCommand", "--bootstrap-server", f"127.0.0.1:{plain}",
                                        "--add", "--allow-principal", "User:alice", "--operation", "Describe", "--cluster"))
            cache = root / "owned-source.ccache"
            exported = run("file-export", [args.credential_probe.resolve(), root / "alice-native.properties", "--export-file", cache])
            if "GSS_FILE_EXPORTED" not in exported or not cache.is_file():
                raise AssertionError("real MIT credential export missing")
            cache.chmod(0o600)
            source_hash = digest(cache)
            values = (root / "alice-native.properties").read_text()
            values = "\n".join(line for line in values.splitlines() if not line.startswith("sasl.kerberos.keytab="))
            write(root / "file-native.properties", values + "\nsasl.kerberos.ccache=FILE:" + str(cache) + "\n")
            native_case("file-cyrus-readback", "file-native.properties")
            api = json.loads(run("file-protocol-readback", [binary, "--output", "json", "-b", f"localhost:{sasl}",
                                 "--timeout-ms", "8000", "--command-config", root / "file-native.properties", "api-versions"], stdout_only=True))
            if api.get("errors") or not any(row.get("broker") == 1 and row.get("api_key") == 36 for row in api["data"]):
                raise AssertionError("FILE protocol readback lacks authenticated broker")
            write(root / "file-wrong-principal.properties", (values + "\nsasl.kerberos.ccache=FILE:" + str(cache) + "\n").replace("principal=alice@", "principal=bob@"))
            native_case("file-wrong-principal", "file-wrong-principal.properties", expected=False)
            if digest(cache) != source_hash:
                raise AssertionError("product modified source FILE credential cache")
            summary.update(status="passed", login_verified=True, file_cache_sha256=source_hash, phase="FILE-cache")
            return
        if args.sdk_lifecycle_only:
            run("bob-sdk-topic-visibility", java("org.apache.kafka.tools.AclCommand", "--bootstrap-server", f"127.0.0.1:{plain}",
                                               "--add", "--allow-principal", "User:bob", "--operation", "Describe", "--topic", "gss-owned-topic"))
            stages = root / "sdk-stages.jsonl"
            audit_start = {file: file.stat().st_size for file in (root / "logs").glob("*authoriz*")}
            output = run("sdk-client-lifecycle", [args.sdk_probe.resolve(), "--exact", "native::native_clients_preserve_credential_isolation",
                                                 "--ignored", "--nocapture", "--test-threads=1"], extra_env={
                "KAFKA_GSS_SDK_BOOTSTRAP": f"localhost:{sasl}",
                "KAFKA_GSS_SDK_ALICE_CONFIG": str(root / "alice-native.properties"),
                "KAFKA_GSS_SDK_BOB_CONFIG": str(root / "bob-native.properties"),
                "KAFKA_GSS_SDK_STAGE_FILE": str(stages),
            })
            if "GSS_SDK_CLIENT_LIFECYCLE_OK" not in output:
                raise AssertionError("actual ignored SDK test did not run")
            records = [json.loads(line) for line in stages.read_text().splitlines()]
            if len({record["pid"] for record in records}) != 1 or [record["stage"] for record in records] != [
                "pair-initial-begin", "pair-initial-end", "alice-dropped", "pair-fresh-begin", "pair-fresh-end", "all-clients-dropped"
            ]:
                raise AssertionError("SDK test lacks same-process complete ownership stages")
            # Read only entries appended during THIS single-PID test execution.
            # No earlier Java/native denial can satisfy the SDK lifecycle case.
            audit = "\n".join(file.read_bytes()[audit_start.get(file, 0):].decode(errors="replace") for file in (root / "logs").glob("*authoriz*"))
            if audit.count("Principal = User:bob is Denied operation = DESCRIBE_CONFIGS") < 2:
                raise AssertionError("exclusive SDK phase lacks two actual bob authorization denials")
            summary.update(status="passed", login_verified=True, phase="SDK-client-lifecycle", sdk_pid=records[0]["pid"])
            return
        if args.generation_isolation_only:
            run("short-keytab-lifetime", [tools["kadmin.local"], "-r", realm, "-q", "modprinc -maxlife 20seconds alice@" + realm])
            before = {name: digest(root / (name + ".keytab")) for name in ("alice", "bob")}
            output = run("keytab-reacquire-old-lease", [args.credential_probe.resolve(), root / "alice-native.properties", "--generation"])
            if "GSS_REACQUIRE_OLD_LEASE_OK" not in output:
                raise AssertionError("real old-generation lease evidence missing")
            output = run("two-client-isolation", [args.credential_probe.resolve(), root / "alice-native.properties", "--isolation", root / "bob-native.properties"])
            if "GSS_TWO_CLIENT_IDENTITY_ISOLATION_OK" not in output:
                raise AssertionError("real two-client identity evidence missing")
            if any(digest(root / (name + ".keytab")) != value for name,value in before.items()):
                raise AssertionError("keytab inputs changed during credential lifecycle")
            summary.update(status="passed", login_verified=True, phase="generation-isolation")
            return
        if args.full_routes:
            for resource in [("topic", "gss-owned-topic", ["Read", "Write"]),
                             ("group", "gss-native-group", ["Read"]),
                             ("cluster", None, ["Describe"])]:
                kind, name, operations = resource
                tail = ["--cluster"] if kind == "cluster" else ["--" + kind, name]
                for operation in operations:
                    tail.extend(["--operation", operation])
                run("acl-full-" + kind, java("org.apache.kafka.tools.AclCommand", "--bootstrap-server", f"127.0.0.1:{plain}",
                                            "--add", "--allow-principal", "User:alice", *tail))
        before = digest(root / "alice.keytab")
        output = run("alice-java-success", java("org.apache.kafka.tools.TopicCommand", "--bootstrap-server", f"localhost:{sasl}",
                    "--command-config", str(root / "alice-java.properties"), "--describe", "--topic", "gss-owned-topic"))
        if "gss-owned-topic" not in output:
            raise AssertionError("Java successful exit lacks actual topic readback")
        if args.credential_probe:
            probe = run("alice-acquire-prewarm", [args.credential_probe.resolve(), root / "alice-native.properties"])
            if probe.strip() != "GSS_ACQUIRE_PREWARM_OK":
                raise AssertionError("credential probe missing explicit success")
        native_case("alice-native-success", "alice-native.properties")
        if args.full_routes:
            base = [binary, "-b", f"localhost:{sasl}", "--timeout-ms", "8000", "--command-config", root / "alice-native.properties"]
            run("alice-native-produce", [*base, "produce", "--topic", "gss-owned-topic", "--sync"], input_data=b"native-gss-owned-payload\n")
            consumed = run("alice-native-consume", [*base, "consume", "--topic", "gss-owned-topic", "--group", "gss-native-group",
                                                   "--from-beginning", "--max-messages", "1", "--timeout-ms", "8000"], stdout_only=True)
            if consumed.strip() != "native-gss-owned-payload":
                raise AssertionError("native consumer did not read the exact produced record")
            run("alice-native-admin", [*base, "configs", "describe", "--topic", "gss-owned-topic", "--all"])
            if args.credential_probe:
                run("alice-direct-rfc4752-probe", [args.credential_probe.resolve(), root / "alice-native.properties", str(sasl)], defer=True)
            api_text = run("alice-protocol-api-versions", [*base, "--output", "json", "api-versions"], stdout_only=True, defer=True)
            if "alice-protocol-api-versions" not in summary["failures"]:
                api = json.loads(api_text)
                if api.get("errors") or not any(row.get("broker") == 1 and row.get("api_key") == 36 for row in api["data"]):
                    raise AssertionError("protocol ApiVersions missing authenticated broker/API readback")
        for label, config in (("wrong-key", "wrong-key-native.properties"), ("wrong-service", "wrong-service-native.properties"),
                              ("forbidden-kinit", "forbidden-kinit-native.properties")):
            native_case(label, config, expected=False)
        if marker.exists():
            raise AssertionError("product executed forbidden external kinit command")
        # ConfigCommand first lists visible topics. Give bob topic visibility,
        # but NOT DescribeConfigs, so Java actually issues the same target API.
        run("bob-topic-visibility", java("org.apache.kafka.tools.AclCommand", "--bootstrap-server", f"127.0.0.1:{plain}",
                                       "--add", "--allow-principal", "User:bob", "--operation", "Describe", "--topic", "gss-owned-topic"))
        denied = run("bob-java-denied", java("org.apache.kafka.tools.ConfigCommand", "--bootstrap-server", f"localhost:{sasl}",
                     "--command-config", str(root / "bob-java.properties"), "--describe", "--entity-type", "topics", "--entity-name", "gss-owned-topic"), expected=False)
        if category(denied) != "authorization":
            raise AssertionError("bob Java must authenticate then fail authorization")
        denied = run("bob-native-denied", [binary, "-b", f"localhost:{sasl}", "--timeout-ms", "8000",
                     "--command-config", root / "bob-native.properties", "configs", "describe", "--topic", "gss-owned-topic"], expected=False, defer=True)
        if category(denied) != "authorization":
            summary["failures"].append("bob-native-denied-missing-authorization-category")
        audits = list((root / "logs").glob("*authoriz*"))
        if not any("Principal = User:bob is Denied operation = DESCRIBE_CONFIGS" in file.read_text(errors="replace") for file in audits):
            raise AssertionError("server audit lacks authenticated bob DescribeConfigs denial")
        native_case("alice-native-recovery", "alice-native.properties")
        if digest(root / "alice.keytab") != before:
            raise AssertionError("client modified supplied keytab")
        run("admin-final-topic", java("org.apache.kafka.tools.TopicCommand", "--bootstrap-server", f"127.0.0.1:{plain}",
                                     "--describe", "--topic", "gss-owned-topic"))
        if summary["failures"]:
            summary["status"] = "failed"
            raise AssertionError("required cases failed; inspect private summary")
        summary.update(status="passed", login_verified=True)
    finally:
        if sys.exc_info()[0] is not None:
            summary["status"] = "failed"
            summary["failure_exception"] = sys.exc_info()[0].__name__
        for label, process in reversed(processes):
            forced = False
            if process.poll() is None:
                os.killpg(process.pid, signal.SIGTERM)
                try:
                    process.wait(timeout=15)
                except subprocess.TimeoutExpired:
                    forced = True
                    os.killpg(process.pid, signal.SIGKILL)
                    process.wait(timeout=5)
            summary["cleanup"].append({"owned_process": label, "exit": process.returncode, "forced": forced})
        write(root / "summary.json", json.dumps(summary, indent=2))
    print(json.dumps({"status": summary["status"], "cases": len(summary["cases"]), "evidence": str(root)}))


if __name__ == "__main__":
    main()
