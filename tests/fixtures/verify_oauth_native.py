#!/usr/bin/env python3
"""Owned Kafka/JWKS oracle; Java and cryptography are test-only dependencies."""
import argparse
import base64
import datetime
import hashlib
import http.server
import json
import os
from pathlib import Path
import socket
import ssl
import subprocess
import tempfile
import threading
import time
import urllib.parse

from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import padding, rsa
from cryptography.x509.oid import NameOID


def encoded(value):
    return base64.urlsafe_b64encode(value).rstrip(b"=").decode()


def port():
    with socket.socket() as stream:
        stream.bind(("127.0.0.1", 0))
        return stream.getsockname()[1]


class Oracle:
    def __init__(self):
        self.key = rsa.generate_private_key(public_exponent=65537, key_size=2048)
        self.other = rsa.generate_private_key(public_exponent=65537, key_size=2048)
        self.issuer = "native-oauth-fixture"
        self.audience = "native-kafka"
        self.secrets = {"client-a": "synthetic-oauth-secret-a", "client-b": "synthetic-oauth-secret-b",
                        "client+encoded": "synthetic+oauth secret/%"}
        self.private = [*self.secrets.values(), "synthetic-wrong-secret"]
        self.calls = []
        self.lock = threading.Lock()
        self.denied = False

    def token(self, principal="client-a", **overrides):
        claims = {"sub": principal, "iss": self.issuer, "aud": self.audience,
                  "iat": int(time.time()) - 1, "exp": int(time.time()) + 120, "scope": "test"}
        wrong_key = overrides.pop("wrong_key", False)
        claims.update(overrides)
        signing = encoded(json.dumps({"alg": "RS256", "kid": "fixture"}).encode()) + "." + encoded(json.dumps(claims).encode())
        signature = (self.other if wrong_key else self.key).sign(signing.encode(), padding.PKCS1v15(), hashes.SHA256())
        value = signing + "." + encoded(signature)
        self.private.append(value)
        return value

    def jwks(self):
        numbers = self.key.public_key().public_numbers()
        def integer(value):
            return encoded(value.to_bytes((value.bit_length() + 7) // 8, "big"))
        return {"keys": [{"kty": "RSA", "kid": "fixture", "alg": "RS256", "use": "sig",
                          "n": integer(numbers.n), "e": integer(numbers.e)}]}


def issuer_server(oracle, context=None):
    class Handler(http.server.BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def reply(self, status, value):
            data = json.dumps(value).encode()
            self.send_response(status)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def do_GET(self):
            self.reply(200, oracle.jwks()) if self.path == "/jwks" else self.reply(404, {})

        def do_POST(self):
            length = int(self.headers.get("Content-Length", "0"))
            if length > 16384:
                self.reply(413, {})
                return
            form = urllib.parse.parse_qs(self.rfile.read(length).decode())
            client = form.get("client_id", [""])[0]
            secret = form.get("client_secret", [""])[0]
            if self.headers.get("Authorization", "").startswith("Basic "):
                try:
                    client, secret = base64.b64decode(self.headers["Authorization"][6:], validate=True).decode().split(":", 1)
                    if self.path == "/encoded":
                        client, secret = urllib.parse.unquote_plus(client), urllib.parse.unquote_plus(secret)
                except (ValueError, UnicodeError):
                    self.reply(401, {})
                    return
            with oracle.lock:
                oracle.calls.append({"path": self.path, "client": client, "denied": oracle.denied})
            if oracle.denied or oracle.secrets.get(client) != secret or form.get("grant_type") != ["client_credentials"]:
                self.reply(401, {"error": "invalid_client"})
                return
            self.reply(200, {"access_token": oracle.token(client), "token_type": "Bearer", "expires_in": 120})

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    if context is not None:
        server.socket = context.wrap_socket(server.socket, server_side=True)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    return server, thread


def tls_files(root, client=False):
    root.mkdir(parents=True, exist_ok=True)
    key = rsa.generate_private_key(public_exponent=65537, key_size=2048)
    now = datetime.datetime.now(datetime.timezone.utc)
    name = x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, "native-oauth-fixture")])
    ca = (x509.CertificateBuilder().subject_name(name).issuer_name(name).public_key(key.public_key())
          .serial_number(x509.random_serial_number()).not_valid_before(now - datetime.timedelta(days=1))
          .not_valid_after(now + datetime.timedelta(days=7)).add_extension(x509.BasicConstraints(ca=True, path_length=None), True)
          .sign(key, hashes.SHA256()))
    server_key = rsa.generate_private_key(public_exponent=65537, key_size=2048)
    leaf = (x509.CertificateBuilder().subject_name(x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, "localhost")]))
            .issuer_name(name).public_key(server_key.public_key()).serial_number(x509.random_serial_number())
            .not_valid_before(now - datetime.timedelta(days=1)).not_valid_after(now + datetime.timedelta(days=7))
            .add_extension(x509.SubjectAlternativeName([x509.DNSName("localhost")]), False)
            .add_extension(x509.ExtendedKeyUsage([x509.oid.ExtendedKeyUsageOID.SERVER_AUTH]), False)
            .sign(key, hashes.SHA256()))
    (root / "ca.pem").write_bytes(ca.public_bytes(serialization.Encoding.PEM))
    (root / "server.pem").write_bytes(server_key.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8,
                                                              serialization.NoEncryption()) + leaf.public_bytes(serialization.Encoding.PEM))
    if client:
        client_key = rsa.generate_private_key(public_exponent=65537, key_size=2048)
        client_leaf = (x509.CertificateBuilder().subject_name(x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, "issuer-client")]))
                       .issuer_name(name).public_key(client_key.public_key()).serial_number(x509.random_serial_number())
                       .not_valid_before(now - datetime.timedelta(days=1)).not_valid_after(now + datetime.timedelta(days=7))
                       .add_extension(x509.ExtendedKeyUsage([x509.oid.ExtendedKeyUsageOID.CLIENT_AUTH]), False).sign(key, hashes.SHA256()))
        (root / "client.pem").write_bytes(client_leaf.public_bytes(serialization.Encoding.PEM))
        (root / "client-key.pem").write_bytes(client_key.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8,
                                                                    serialization.NoEncryption()))


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", required=True)
    parser.add_argument("--kafka-home", required=True)
    args = parser.parse_args()
    binary, home = Path(args.binary).resolve(), Path(args.kafka_home).resolve()
    root = Path(tempfile.mkdtemp(prefix="kafka-native-oauth-"))
    os.chmod(root, 0o700)
    oracle = Oracle()
    issuer, issuer_thread = issuer_server(oracle)
    other_issuers = []
    broker = None
    evidence = []
    print("evidence directory:", root, flush=True)

    def run(label, command, *, success=True, data=None, timeout=35):
        result = subprocess.run(list(map(str, command)), input=data, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=timeout)
        output = result.stdout.decode(errors="replace")
        assert all(secret not in output for secret in oracle.private), "credential guard blocked diagnostic disclosure"
        (root / (label + ".log")).write_text(output)
        if success:
            assert result.returncode == 0, (label, result.returncode, "see sanitized evidence log")
        else:
            assert result.returncode != 0, (label, "negative path unexpectedly succeeded")
        evidence.append({"case": label, "exit": result.returncode, "success_expected": success})
        return output

    def java(klass, *tail):
        return ["java", "-Xms32m", "-Xmx384m", "-XX:ActiveProcessorCount=2",
                f"-Dorg.apache.kafka.sasl.oauthbearer.allowed.urls={issuer_url}/jwks", "-cp", str(home / "libs" / "*"), klass, *map(str, tail)]

    try:
        tls_files(root)
        issuer_root = root / "issuer-tls"
        tls_files(issuer_root, client=True)
        for mutual in [False, True]:
            context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
            context.minimum_version = ssl.TLSVersion.TLSv1_2
            context.load_cert_chain(issuer_root / "server.pem")
            if mutual:
                context.verify_mode = ssl.CERT_REQUIRED
                context.load_verify_locations(issuer_root / "ca.pem")
            other_issuers.append(issuer_server(oracle, context))
        plain, controller, oauth_plain, oauth_ssl = port(), port(), port(), port()
        endpoint = f"127.0.0.1:{plain}"
        issuer_url = f"http://127.0.0.1:{issuer.server_port}"
        config = root / "server.properties"
        config.write_text(f"""process.roles=broker,controller
node.id=1
controller.quorum.voters=1@127.0.0.1:{controller}
controller.listener.names=CONTROLLER
inter.broker.listener.name=PLAINTEXT
listeners=PLAINTEXT://127.0.0.1:{plain},CONTROLLER://127.0.0.1:{controller},OAUTH://127.0.0.1:{oauth_plain},OAUTHSSL://127.0.0.1:{oauth_ssl}
advertised.listeners=PLAINTEXT://{endpoint},OAUTH://localhost:{oauth_plain},OAUTHSSL://localhost:{oauth_ssl}
listener.security.protocol.map=PLAINTEXT:PLAINTEXT,CONTROLLER:PLAINTEXT,OAUTH:SASL_PLAINTEXT,OAUTHSSL:SASL_SSL
log.dirs={root / 'data'}
offsets.topic.replication.factor=1
transaction.state.log.replication.factor=1
transaction.state.log.min.isr=1
group.initial.rebalance.delay.ms=0
ssl.keystore.type=PEM
ssl.keystore.location={root / 'server.pem'}
sasl.enabled.mechanisms=OAUTHBEARER
sasl.oauthbearer.jwks.endpoint.url={issuer_url}/jwks
sasl.oauthbearer.expected.issuer={oracle.issuer}
sasl.oauthbearer.expected.audience={oracle.audience}
""")
        with config.open("a") as out:
            for listener in ["oauth", "oauthssl"]:
                out.write(f"listener.name.{listener}.oauthbearer.sasl.jaas.config=org.apache.kafka.common.security.oauthbearer.OAuthBearerLoginModule required;\n")
                out.write(f"listener.name.{listener}.oauthbearer.sasl.server.callback.handler.class=org.apache.kafka.common.security.oauthbearer.OAuthBearerValidatorCallbackHandler\n")
        run("format", [binary, "storage", "format", "--config", config, "--cluster-id", "MkU3OEVBNTcwNTJENDM2Qk", "--release-version", "4.3-IV0"])
        with (root / "broker.log").open("wb") as log:
            broker = subprocess.Popen(java("kafka.Kafka", config), stdout=log, stderr=subprocess.STDOUT)
        deadline = time.monotonic() + 90
        while time.monotonic() < deadline:
            ready = subprocess.run([str(binary), "-b", endpoint, "--timeout-ms", "1000", "topics", "list"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            if ready.returncode == 0:
                break
            assert broker.poll() is None, "broker failed; inspect private broker log"
            time.sleep(0.2)
        else:
            raise AssertionError("broker readiness deadline")
        properties = root / "client.properties"

        def cli(label, *tail, success=True, data=None):
            return run(label, [binary, "-b", bootstrap, "--timeout-ms", "5000", "--command-config", properties, *tail], success=success, data=data)

        for security, listener_port in [("SASL_PLAINTEXT", oauth_plain), ("SASL_SSL", oauth_ssl)]:
            bootstrap = f"localhost:{listener_port}"
            base = f"security.protocol={security}\nsasl.mechanism=OAUTHBEARER\nssl.ca.location={root / 'ca.pem'}\nmessage.timeout.ms=5000\nsocket.timeout.ms=5000\n"
            token = oracle.token()
            (root / "access.jwt").write_text(token + "\n")
            sources = {
                "static": f"sasl.oauthbearer.token={token}\n",
                "file": f"sasl.oauthbearer.token.file={root / 'access.jwt'}\n",
                "file-url": f"sasl.oauthbearer.token.endpoint.url=file://{root / 'access.jwt'}\n",
            }
            for method, path, extra in [("basic", "token", ""), ("encoded", "encoded", "sasl.oauthbearer.header.urlencode=true\n"),
                                        ("post", "token", "sasl.oauthbearer.credentials.location=post\n")]:
                client = "client+encoded" if method == "encoded" else "client-a"
                sources[method] = (f"sasl.oauthbearer.token.endpoint.url={issuer_url}/{path}\nsasl.oauthbearer.client.id={client}\n"
                                   f"sasl.oauthbearer.client.secret={oracle.secrets[client]}\n" + extra)
            for index, method in enumerate(["https", "https-mtls"]):
                server = other_issuers[index][0]
                sources[method] = (f"sasl.oauthbearer.token.endpoint.url=https://localhost:{server.server_port}/token\n"
                                   f"sasl.oauthbearer.client.id=client-b\nsasl.oauthbearer.client.secret={oracle.secrets['client-b']}\n"
                                   f"sasl.oauthbearer.ssl.ca.location={issuer_root / 'ca.pem'}\n")
                if index:
                    sources[method] += (f"sasl.oauthbearer.ssl.certificate.location={issuer_root / 'client.pem'}\n"
                                        f"sasl.oauthbearer.ssl.key.location={issuer_root / 'client-key.pem'}\n")
            for source, setting in sources.items():
                properties.write_text(base + setting)
                label = security.lower() + "-" + source
                topic = "oauth-" + label
                cli(label + "-admin", "topics", "create", "--topic", topic, "--partitions", "1", "--replication-factor", "1")
                cli(label + "-produce", "produce", "--topic", topic, "--sync", data=b"oauth-record\n")
                record = cli(label + "-consume", "consume", "--topic", topic, "--partition", "0", "--offset", "earliest", "--max-messages", "1", "--timeout-ms", "10000")
                assert "oauth-record" in record
                cli(label + "-protocol", "configs", "describe", "--entity-type", "broker-loggers", "--entity-name", "1")
            for label, override in [("wrong-signature", {"wrong_key": True}), ("wrong-issuer", {"iss": "other"}),
                                    ("wrong-audience", {"aud": "other"}), ("expired", {"exp": 1})]:
                properties.write_text(base + f"sasl.oauthbearer.token={oracle.token(**override)}\n")
                cli(security.lower() + "-" + label + "-native", "topics", "list", success=False)
                cli(security.lower() + "-" + label + "-protocol", "configs", "describe", "--entity-type", "broker-loggers", "--entity-name", "1", success=False)
            invalid_sources = {
                "wrong-client-secret": sources["basic"].replace(oracle.secrets["client-a"], "synthetic-wrong-secret"),
                "wrong-issuer-ca": sources["https"].replace(str(issuer_root / "ca.pem"), str(root / "ca.pem")),
                "missing-issuer-cert": sources["https-mtls"].split("sasl.oauthbearer.ssl.certificate.location")[0],
            }
            for label, setting in invalid_sources.items():
                properties.write_text(base + setting)
                # A valid credential must be able to complete these operations:
                # use the already-created, seeded static-token topic.
                existing_topic = "oauth-" + security.lower() + "-static"
                for operation, tail, data in [
                    ("admin", ["topics", "list"], None),
                    ("produce", ["produce", "--topic", existing_topic, "--sync"], b"rejected-record\n"),
                    ("consume", ["consume", "--topic", existing_topic, "--partition", "0", "--offset", "earliest", "--max-messages", "1", "--timeout-ms", "3000"], None),
                    ("protocol", ["configs", "describe", "--entity-type", "broker-loggers", "--entity-name", "1"], None),
                ]:
                    cli(security.lower() + "-" + label + "-" + operation, *tail, success=False, data=data)
        (root / "issuer-requests.json").write_text(json.dumps(oracle.calls, indent=2))
        (root / "results.json").write_text(json.dumps({"binary_sha256": hashlib.sha256(binary.read_bytes()).hexdigest(), "cases": evidence}, indent=2))
        print("OAuth broker matrix passed:", len(evidence) - 1, "cases", flush=True)
    finally:
        if broker is not None and broker.poll() is None:
            broker.terminate()
            try:
                broker.wait(timeout=20)
            except subprocess.TimeoutExpired:
                broker.kill()
                broker.wait()
        issuer.shutdown()
        issuer.server_close()
        issuer_thread.join(timeout=5)
        for server, thread in other_issuers:
            server.shutdown()
            server.server_close()
            thread.join(timeout=5)
        (root / "cleanup.json").write_text(json.dumps({"broker_exited": broker is None or broker.poll() is not None,
                                                       "issuer_exited": not issuer_thread.is_alive() and all(not thread.is_alive() for _, thread in other_issuers)}))


if __name__ == "__main__":
    main()
