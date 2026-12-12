#!/usr/bin/env python3
"""Actual standard SSL RMI sockets, CA/name refusal, and no TLS downgrade/retry."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import selectors
import shutil
import socket
import subprocess
import tempfile
import threading


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", required=True)
    parser.add_argument("--keep", action="store_true")
    args = parser.parse_args()
    root = Path(tempfile.mkdtemp(prefix="kafka-native-jmx-tls-"))
    print("evidence directory:", root, flush=True)
    binary = str(Path(args.binary).resolve())
    processes = []
    passed = False

    def port():
        with socket.socket() as reserved:
            reserved.bind(("127.0.0.1", 0))
            return reserved.getsockname()[1]

    def run(label, command, success=True, env=None):
        result = subprocess.run(list(map(str, command)), capture_output=True, text=True, timeout=45, env=env)
        (root / (label + ".stdout")).write_text(result.stdout)
        (root / (label + ".stderr")).write_text(result.stderr)
        assert "jmx-fixture-secret" not in result.stdout + result.stderr
        if success:
            assert result.returncode == 0, (label, result.returncode, result.stdout, result.stderr)
        return result

    def java_args():
        return ["java", "-Xms32m", "-Xmx128m", "-XX:ActiveProcessorCount=2",
                f"-Djavax.net.ssl.keyStore={root / 'server.p12'}", "-Djavax.net.ssl.keyStorePassword=fixture-store-password",
                f"-Djavax.net.ssl.trustStore={root / 'server.p12'}", "-Djavax.net.ssl.trustStorePassword=fixture-store-password",
                "-cp", str(root), "NativeJmxFixture"]

    def start(mode, bad_host=False, mutual=False):
        backend = port()
        label = mode + ("-bad-host" if bad_host else "") + ("-mtls" if mutual else "")
        log = (root / (label + "-server.log")).open("wb")
        process = subprocess.Popen([*java_args(), "server", str(backend), str(root / (label + ".ser")), "auth", mode,
                                    *(["bad-host"] if bad_host else []), *(["mtls"] if mutual else [])], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=log)
        processes.append((process, log))
        with selectors.DefaultSelector() as selector:
            selector.register(process.stdout, selectors.EVENT_READ)
            assert selector.select(15), "TLS JMX readiness timeout"
            line = process.stdout.readline().decode().strip()
        assert line.startswith("READY "), (line, process.poll())
        return line.removeprefix("READY "), backend

    def native(label, url, config, mode, success=True, env=None):
        command = [binary, "--output", "json", "jmx", "--jmx-url", url,
                           "--object-name", "fixture:type=Sample", "--attributes", "Value,Name", "--one-time",
                           "--jmx-auth-prop", "fixture=jmx-fixture-secret",
                           "--jmx-ssl-enable", str(mode == "tls").lower(), "--request-timeout-ms", "5000"]
        if config is not None:
            command += ["--jmx-config", config]
        return run(label, command, success, env)

    def oracle(label, url, mode):
        result = run(label, [*java_args(), "query", url, "auth", mode])
        assert result.stdout.splitlines() == ["42", "native-jmx-fixture", "1"], result.stdout

    try:
        run("compile", ["javac", "-J-Xmx128m", "-J-XX:ActiveProcessorCount=2", "-d", root, Path(__file__).with_name("NativeJmxFixture.java")])
        run("keytool", ["keytool", "-J-Xmx128m", "-J-XX:ActiveProcessorCount=2", "-genkeypair", "-alias", "fixture", "-keyalg", "RSA", "-keysize", "2048",
                        "-keystore", root / "server.p12", "-storetype", "PKCS12", "-storepass", "fixture-store-password",
                        "-keypass", "fixture-store-password", "-dname", "CN=localhost", "-ext", "SAN=ip:127.0.0.1,dns:localhost",
                        "-validity", "2", "-noprompt"])
        run("export-ca", ["keytool", "-J-Xmx128m", "-J-XX:ActiveProcessorCount=2", "-exportcert", "-rfc", "-alias", "fixture", "-keystore", root / "server.p12",
                          "-storepass", "fixture-store-password", "-file", root / "ca.pem"])
        config = root / "client.properties"
        config.write_text(f"ssl.ca.location={root / 'ca.pem'}\n")
        wrong = root / "wrong-ca.properties"
        # Default platform roots cannot trust this newly generated self-signed CA.
        wrong.write_text("security.protocol=SSL\n")
        (root / "empty-ca-dir").mkdir()
        system_roots = {**os.environ, "SSL_CERT_FILE": str(root / "ca.pem"), "SSL_CERT_DIR": str(root / "empty-ca-dir")}
        (root / "binary-sha256.txt").write_text(hashlib.sha256(Path(binary).read_bytes()).hexdigest() + "\n")
        for mode in ["remote-tls", "tls"]:
            url, backend = start(mode)
            result = native(mode + "-read", url, config, mode)
            document = json.loads(result.stdout)
            assert not document["errors"] and {row["attribute"]: row["value"] for row in document["data"]} == {
                "Value": 42, "Name": "native-jmx-fixture"}, document
            oracle(mode + "-oracle-closed", url, mode)
            no_file = native(mode + "-empty-shared-policy", url, None, mode, env=system_roots)
            document = json.loads(no_file.stdout)
            assert not document["errors"] and {row["attribute"]: row["value"] for row in document["data"]} == {
                "Value": 42, "Name": "native-jmx-fixture"}, document
            oracle(mode + "-empty-policy-closed", url, mode)
            print("PASS", mode, "actual standard SSL factory + native verified certificate + authenticated reads + session close", flush=True)
            if mode == "tls":
                # Count actual TCP attempts to the TLS registry. A bad CA must
                # cause exactly one TLS attempt, no plaintext retry/downgrade.
                listener = socket.socket()
                listener.bind(("127.0.0.1", 0))
                listener.listen()
                listener.settimeout(.2)
                front = listener.getsockname()[1]
                stop = threading.Event()
                evidence = {"connections": 0, "client_prefixes": []}
                workers = []

                def proxy_connection(client):
                    with client, socket.create_connection(("127.0.0.1", backend), timeout=5) as server:
                        client.settimeout(5)
                        first = client.recv(65536)
                        evidence["client_prefixes"].append(first[:5].hex())
                        server.sendall(first)

                        def forward(source, target):
                            try:
                                while True:
                                    chunk = source.recv(65536)
                                    if not chunk:
                                        break
                                    target.sendall(chunk)
                            except OSError:
                                pass
                            finally:
                                try:
                                    target.shutdown(socket.SHUT_WR)
                                except OSError:
                                    pass

                        upstream = threading.Thread(target=forward, args=(client, server))
                        upstream.start()
                        forward(server, client)
                        upstream.join(6)
                        assert not upstream.is_alive()

                def accept():
                    while not stop.is_set():
                        try:
                            client, _ = listener.accept()
                        except socket.timeout:
                            continue
                        evidence["connections"] += 1
                        worker = threading.Thread(target=proxy_connection, args=(client,))
                        workers.append(worker)
                        worker.start()

                accepting = threading.Thread(target=accept)
                accepting.start()
                try:
                    proxy_url = f"service:jmx:rmi:///jndi/rmi://127.0.0.1:{front}/jmxrmi"
                    result = native("bad-ca-one-attempt", proxy_url, wrong, mode, success=False)
                    assert result.returncode != 0 and (
                        "TLS handshake failed" in result.stderr
                        or "Native TLS handshake or certificate verification failed" in result.stderr
                    ), result.stderr
                finally:
                    stop.set()
                    accepting.join(2)
                    listener.close()
                    for worker in workers:
                        worker.join(7)
                    assert not accepting.is_alive() and all(not worker.is_alive() for worker in workers)
                    (root / "bad-ca-proxy.json").write_text(json.dumps(evidence))
                assert evidence["connections"] == 1 and len(evidence["client_prefixes"]) == 1 and evidence["client_prefixes"][0].startswith("16"), evidence
                oracle("bad-ca-server-healthy-no-session", url, mode)
                print("PASS bad CA actual single TLS connection, no plaintext downgrade/retry, no JMX session", flush=True)

        url, _ = start("remote-tls", bad_host=True)
        result = native("bad-hostname", url, config, "remote-tls", success=False)
        # The shared native backend deliberately normalizes TLS details. The
        # independent JSSE oracle below verifies the exact hostname cause.
        assert result.returncode != 0 and (
            "Native TLS handshake or certificate verification failed" in result.stderr
            or ("certificate" in result.stderr.lower() and "name" in result.stderr.lower())
        ), result.stderr
        result = run("bad-hostname-java-oracle", [*java_args(), "query", url, "auth", "remote-tls"], success=False)
        assert result.returncode != 0 and "No subject alternative names matching IP address 127.0.0.2" in result.stderr, result.stderr
        # The independent local application channel checks real session state
        # even though both remote clients correctly refuse the wrong identity.
        server = processes[-1][0]
        server.stdin.write(b"count\n")
        server.stdin.flush()
        with selectors.DefaultSelector() as selector:
            selector.register(server.stdout, selectors.EVENT_READ)
            assert selector.select(5), "local session oracle timeout"
            assert server.stdout.readline().decode().strip() == "COUNT 0"
        print("PASS advertised endpoint hostname mismatch: native and Java both reject; actual server has zero sessions", flush=True)

        # Exercise the native client identity configuration, rather than merely
        # inferring support from the shared TLS loader's public interface.
        run("extract-client-key", ["openssl", "pkcs12", "-in", root / "server.p12", "-passin", "pass:fixture-store-password",
                                   "-nocerts", "-nodes", "-out", root / "client-with-attributes.key"])
        run("normalize-client-key", ["openssl", "pkey", "-in", root / "client-with-attributes.key", "-out", root / "client.key"])
        identity = root / "identity.properties"
        identity.write_text(config.read_text() + f"ssl.certificate.location={root / 'ca.pem'}\nssl.key.location={root / 'client.key'}\n")
        url, _ = start("tls", mutual=True)
        result = native("mutual-tls-read", url, identity, "tls")
        document = json.loads(result.stdout)
        assert not document["errors"] and {row["attribute"]: row["value"] for row in document["data"]} == {
            "Value": 42, "Name": "native-jmx-fixture"}, document
        oracle("mutual-tls-java-oracle-closed", url, "tls")
        result = native("mutual-tls-missing-identity", url, config, "tls", success=False)
        assert result.returncode != 0 and "certificate" in result.stderr.lower(), result.stderr
        server = processes[-1][0]
        server.stdin.write(b"count\n")
        server.stdin.flush()
        with selectors.DefaultSelector() as selector:
            selector.register(server.stdout, selectors.EVENT_READ)
            assert selector.select(5) and server.stdout.readline().decode().strip() == "COUNT 0"
        print("PASS actual mandatory client certificate identity; missing identity rejected with zero sessions", flush=True)
        passed = True
    finally:
        cleanup = []
        for process, log in processes:
            process.stdin.close()
            forced = False
            try:
                process.wait(timeout=15)
            except subprocess.TimeoutExpired:
                forced = True
                process.kill()
                process.wait()
            cleanup.append({"pid": process.pid, "exit_code": process.returncode, "forced": forced})
            process.stdout.close()
            log.close()
        (root / "cleanup.json").write_text(json.dumps({"passed": passed, "servers": cleanup}))
        assert all(item["exit_code"] == 0 and not item["forced"] for item in cleanup), cleanup
        if passed and not args.keep:
            shutil.rmtree(root)


if __name__ == "__main__":
    main()
