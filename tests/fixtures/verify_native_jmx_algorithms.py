#!/usr/bin/env python3
"""Real Ed448/DSA JMX TLS queries using encrypted synthetic key oracles."""
import argparse
import base64
import hashlib
import json
import os
from pathlib import Path
import selectors
import signal
import socket
import subprocess
import tempfile
import time


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True)
    parser.add_argument("--oracle-dir", help="optional pre-generated encrypted stores; default creates owned Java oracles")
    args = parser.parse_args()
    root = Path(tempfile.mkdtemp(prefix="kafka-native-jmx-algorithms-"))
    print("evidence directory:", root, flush=True)
    binary = str(Path(args.binary).resolve())
    source = Path(args.oracle_dir) if args.oracle_dir else root / "generated-key-oracle"
    servers = []
    passed = False
    password = "fixture-store"
    key_password = "jks-key-password"
    dsa_native = "DHE-DSS-AES128-GCM-SHA256:DHE-DSS-AES256-GCM-SHA384"
    dsa_java = "TLS_DHE_DSS_WITH_AES_128_GCM_SHA256,TLS_DHE_DSS_WITH_AES_256_GCM_SHA384"

    def run(label, command, success=True, env=None):
        result = subprocess.run(list(map(str, command)), capture_output=True, text=True, timeout=45, env=env)
        (root / (label + ".stdout")).write_text(result.stdout)
        (root / (label + ".stderr")).write_text(result.stderr)
        assert "jmx-fixture-secret" not in result.stdout + result.stderr
        if success:
            assert result.returncode == 0, (label, result.returncode, result.stdout, result.stderr)
        return result

    def read_line(server):
        with selectors.DefaultSelector() as selector:
            selector.register(server.stdout, selectors.EVENT_READ)
            assert selector.select(15), "JMX readiness/session oracle timeout"
            return server.stdout.readline().decode().strip()

    def start(algorithm, protocol, bad_host=False):
        with socket.socket() as reserved:
            reserved.bind(("127.0.0.1", 0))
            port = reserved.getsockname()[1]
        label = algorithm + protocol + ("-bad-host" if bad_host else "")
        log = (root / (label + ".server.log")).open("wb")
        command = ["java", "-Xms32m", "-Xmx128m", "-XX:ActiveProcessorCount=2", "-Djava.rmi.dgc.leaseValue=1000",
                   f"-Djavax.net.ssl.keyStore={root / (algorithm + '.p12')}",
                   f"-Djavax.net.ssl.keyStorePassword={password}", f"-Dfixture.tls.protocols={protocol}"]
        if algorithm == "dsa" and protocol == "TLSv1.2":
            command += [f"-Dfixture.tls.ciphers={dsa_java}"]
        if algorithm == "dsa" and protocol == "TLSv1.3":
            command += ["-Djavax.net.debug=ssl:handshake"]
        command += ["-cp", str(root), "NativeJmxFixture", "server", str(port), str(root / (label + ".ser")), "remote-tls", "auth"]
        if bad_host:
            command += ["bad-host"]
        server = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=log)
        servers.append((server, log))
        ready = read_line(server)
        assert ready.startswith("READY "), (label, ready, server.poll())
        return server, ready.removeprefix("READY ")

    def no_sessions(server):
        server.stdin.write(b"ids\n")
        server.stdin.flush()
        assert read_line(server).strip() == "IDS", "native query left a live JMX session"

    def native(label, server, url, config, success=True, env=None):
        command = [binary, "--output", "json", "jmx", "--jmx-url", url, "--object-name", "fixture:type=Sample",
                   "--attributes", "Value,Name", "--jmx-auth-prop", "fixture=jmx-fixture-secret", "--one-time"]
        if config:
            command += ["--jmx-config", config]
        result = run(label, command, success, env)
        no_sessions(server)
        if success:
            document = json.loads(result.stdout)
            assert not document["errors"] and {row["attribute"]: row["value"] for row in document["data"]} == {
                "Value": 42, "Name": "native-jmx-fixture"}, document
        else:
            assert result.returncode != 0 and "TLS" in result.stderr, (label, result.returncode, result.stderr)
        return result

    def polling(server, url, config):
        path = root / "ed448-continuous.stdout"
        with path.open("wb") as output, (root / "ed448-continuous.stderr").open("wb") as error:
            client = subprocess.Popen([binary, "--output", "json", "jmx", "--jmx-url", url,
                                       "--object-name", "fixture:type=Sample", "--attributes", "Slow",
                                       "--jmx-auth-prop", "fixture=jmx-fixture-secret", "--jmx-config", str(config),
                                       "--reporting-interval", "1500"], stdout=output, stderr=error)
            try:
                decoder = json.JSONDecoder()
                deadline = time.monotonic() + 20
                values = []
                while time.monotonic() < deadline:
                    text = path.read_text()
                    values = []
                    while text.strip():
                        try:
                            document, end = decoder.raw_decode(text.lstrip())
                        except json.JSONDecodeError:
                            break
                        text = text.lstrip()[end:]
                        assert not document["errors"], document
                        values += [row["value"] for row in document["data"]]
                    if len(values) >= 2:
                        break
                    assert client.poll() is None, "TLS polling exited before two samples"
                    time.sleep(0.1)
                assert len(values) >= 2 and values[1] > values[0], values
                client.send_signal(signal.SIGINT)
                assert client.wait(timeout=15) == 0
            finally:
                if client.poll() is None:
                    client.kill()
                    client.wait()
        no_sessions(server)

    try:
        if not args.oracle_dir:
            source.mkdir(mode=0o700)
            for algorithm, signature in [("ed448", "Ed448"), ("dsa", "SHA256withDSA")]:
                command = ["keytool", "-genkeypair", "-alias", "identity", "-keyalg", signature if algorithm == "ed448" else "DSA",
                           "-sigalg", signature, "-dname", "CN=alice", "-validity", "2", "-ext", "EKU=clientAuth",
                           "-storetype", "PKCS12", "-keystore", source / (algorithm + ".p12"),
                           "-storepass", password, "-keypass", password]
                if algorithm == "dsa":
                    command += ["-keysize", "2048"]
                run(algorithm + "-generate-encrypted-source", command)
            # Same Java key roundtrip oracle as the auth fixture, without its
            # broker matrix or any plaintext signing-key export.
            run("generate-java-key-oracle", ["java", "-Xmx128m", Path(__file__).parent / "kafka-jks" / "KeyAlgorithmOracle.java",
                                            source, "ed448", "dsa"])
            for algorithm in ("ed448", "dsa"):
                (source / (algorithm + ".jks.b64")).write_bytes(base64.b64encode((source / (algorithm + ".jks")).read_bytes()))
            for path in source.iterdir():
                path.chmod(0o600)
        run("compile", ["javac", "-J-Xmx128m", "-d", root, Path(__file__).with_name("NativeJmxFixture.java")])
        for algorithm, signature in [("ed448", "Ed448"), ("dsa", "SHA256withDSA")]:
            store = root / (algorithm + ".jks")
            store.write_bytes(base64.b64decode((source / (algorithm + ".jks.b64")).read_bytes()))
            expected = (source / (algorithm + ".sha256")).read_text().strip()
            before = run(algorithm + "-original-key-fingerprint", ["java", "-Xmx128m", "-cp", root,
                         "NativeJmxFixture", "key-fingerprint", store, password, key_password]).stdout.strip()
            assert before == expected
            # Source identities have clientAuth EKU. Change only the owned
            # copy's public certificate to serverAuth/SAN; retain the actual
            # encrypted oracle private key, never print or export plaintext.
            run(algorithm + "-server-csr", ["keytool", "-certreq", "-alias", "identity", "-keystore", store,
                                            "-storetype", "JKS", "-storepass", password, "-keypass", key_password,
                                            "-sigalg", signature, "-dname", "CN=localhost", "-file", root / (algorithm + ".csr")])
            ca_key = root / (algorithm + "-ca.key")
            ca = root / (algorithm + ".pem")
            run(algorithm + "-ca", ["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", ca_key,
                                   "-out", ca, "-days", "2", "-subj", "/CN=JMX-test-" + algorithm])
            extensions = root / (algorithm + ".ext")
            extensions.write_text("extendedKeyUsage=serverAuth\nsubjectAltName=IP:127.0.0.1,DNS:localhost\n")
            leaf = root / (algorithm + "-leaf.pem")
            run(algorithm + "-server-cert", ["openssl", "x509", "-req", "-in", root / (algorithm + ".csr"),
                                            "-CA", ca, "-CAkey", ca_key, "-CAcreateserial", "-out", leaf,
                                            "-days", "2", "-extfile", extensions])
            ca_key.unlink()
            for alias, certificate in [("jmx-test-ca", ca), ("identity", leaf)]:
                run(algorithm + "-import-" + alias, ["keytool", "-importcert", "-noprompt", "-alias", alias,
                                                    "-keystore", store, "-storepass", password, "-keypass", key_password,
                                                    "-file", certificate])
            run(algorithm + "-server-p12", ["keytool", "-importkeystore", "-noprompt", "-srckeystore", store,
                                           "-srcstoretype", "JKS", "-srcstorepass", password, "-srckeypass", key_password,
                                           "-srcalias", "identity", "-destkeystore", root / (algorithm + ".p12"),
                                           "-deststoretype", "PKCS12", "-deststorepass", password, "-destkeypass", password])
            run(algorithm + "-inspect-cert", ["keytool", "-list", "-v", "-alias", "identity", "-keystore", store,
                                             "-storepass", password])
            after = run(algorithm + "-server-key-fingerprint", ["java", "-Xmx128m", "-cp", root,
                        "NativeJmxFixture", "key-fingerprint", root / (algorithm + ".p12"), password, password]).stdout.strip()
            assert after == expected, "server fixture did not retain the frozen oracle private key"
        configs = {}
        for algorithm in ["ed448", "dsa"]:
            path = root / (algorithm + ".properties")
            path.write_text(f"ssl.ca.location={root / (algorithm + '.pem')}\n" +
                            (f"ssl.cipher.suites={dsa_native}\n" if algorithm == "dsa" else ""))
            configs[algorithm] = path
            wrong_ca = root / (algorithm + "-wrong-ca.properties")
            other = "dsa" if algorithm == "ed448" else "ed448"
            wrong_ca.write_text(path.read_text().replace(str(root / (algorithm + ".pem")), str(root / (other + ".pem"))))
            configs[algorithm + "-wrong-ca"] = wrong_ca
        (root / "binary-sha256.txt").write_text(hashlib.sha256(Path(binary).read_bytes()).hexdigest() + "\n")
        ed_server, ed_url = start("ed448", "TLSv1.3")
        native("ed448-config-positive", ed_server, ed_url, configs["ed448"])
        environment = os.environ.copy()
        environment["SSL_CERT_FILE"] = str(root / "ed448.pem")
        environment["SSL_CERT_DIR"] = str(root / "empty-roots")
        (root / "empty-roots").mkdir()
        native("ed448-shared-no-file-positive", ed_server, ed_url, None, env=environment)
        polling(ed_server, ed_url, configs["ed448"])
        native("ed448-wrong-ca", ed_server, ed_url, configs["ed448-wrong-ca"], False)
        print("PASS real Ed448 TLS1.3 explicit/no-file queries and slow polling beyond short lease; SIGINT0, wrong CA refusal/session0", flush=True)
        dsa_server, dsa_url = start("dsa", "TLSv1.2")
        native("dsa-tls12-positive", dsa_server, dsa_url, configs["dsa"])
        java = run("dsa-java-query", ["java", "-Xmx128m", "-XX:ActiveProcessorCount=2",
                                     f"-Djavax.net.ssl.trustStore={root / 'dsa.p12'}", f"-Djavax.net.ssl.trustStorePassword={password}",
                                     f"-Djdk.tls.client.cipherSuites={dsa_java}", "-Djdk.tls.client.protocols=TLSv1.2",
                                     "-cp", root, "NativeJmxFixture", "query", dsa_url, "auth", "remote-tls"])
        assert java.stdout.splitlines()[:2] == ["42", "native-jmx-fixture"], java.stdout
        no_sessions(dsa_server)
        default_ciphers = root / "dsa-default.properties"
        default_ciphers.write_text(f"ssl.ca.location={root / 'dsa.pem'}\n")
        native("dsa-explicit-cipher-required", dsa_server, dsa_url, default_ciphers, False)
        native("dsa-wrong-ca", dsa_server, dsa_url, configs["dsa-wrong-ca"], False)
        refused_server, refused_url = start("dsa", "TLSv1.3")
        native("dsa-server-tls13-refusal", refused_server, refused_url, configs["dsa"], False)
        assert "No available authentication scheme" in (root / "dsaTLSv1.3.server.log").read_text(), "missing actual JSSE DSA/TLS1.3 refusal evidence"
        print("PASS actual DSA TLS1.2 query and independent Java equality; missing explicit cipher/wrong CA/TLS1.3 peer refusal", flush=True)
        wrong_server, wrong_url = start("ed448", "TLSv1.3", True)
        native("ed448-wrong-host", wrong_server, wrong_url, configs["ed448"], False)
        print("PASS Ed448 advertised hostname mismatch refused, no session", flush=True)
        passed = True
    finally:
        cleanup = []
        for server, log in reversed(servers):
            server.stdin.close()
            forced = False
            try:
                server.wait(timeout=15)
            except subprocess.TimeoutExpired:
                forced = True
                server.kill()
                server.wait()
            server.stdout.close()
            log.close()
            cleanup.append({"pid": server.pid, "exit_code": server.returncode, "forced": forced})
        (root / "cleanup.json").write_text(json.dumps({"passed": passed, "servers": cleanup}))
        assert all(item["exit_code"] == 0 and not item["forced"] for item in cleanup), cleanup


if __name__ == "__main__":
    main()
