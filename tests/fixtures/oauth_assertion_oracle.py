"""Independent test-only JWS signing/verification and finite OAuth profiles."""
import base64
import json
import subprocess
from pathlib import Path
import time
import uuid

from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec, ed25519, ed448, padding, rsa, utils


def encoded(value):
    return base64.urlsafe_b64encode(value).rstrip(b"=").decode()


def decoded(value):
    return base64.urlsafe_b64decode(value + "=" * (-len(value) % 4))


class AssertionOracle:
    PASSWORD = "synthetic-assertion-key-password"

    def __init__(self, root, endpoint, private):
        self.root = Path(root) / "assertions"
        self.root.mkdir()
        self.endpoint = endpoint
        self.private = private
        self.private.append(self.PASSWORD)
        self.private.extend(["synthetic-wrong-key-password", "PRIVATE-MALFORMED-KEY", "PRIVATE-UNSUPPORTED-RETRIEVER"])
        self.keys = {}
        self.sources = {}
        self.java_cases = []
        rsa_key = rsa.generate_private_key(public_exponent=65537, key_size=2048)
        for algorithm in ["RS256", "RS384", "RS512", "PS256", "PS384", "PS512"]:
            self.profile("signed-" + algorithm.lower(), algorithm, rsa_key)
        for algorithm, curve in [("ES256", ec.SECP256R1()), ("ES384", ec.SECP384R1()), ("ES512", ec.SECP521R1())]:
            self.profile("signed-" + algorithm.lower(), algorithm, ec.generate_private_key(curve))
        self.profile("signed-ed25519", "EdDSA", ed25519.Ed25519PrivateKey.generate())
        self.profile("signed-ed448", "EdDSA", ed448.Ed448PrivateKey.generate())
        self.profile("signed-encrypted", "RS256", rsa_key, encrypted=True)
        self.profile("signed-template", "RS256", rsa_key, template=True)
        self.profile("signed-inline", "RS256", rsa_key)
        inline_key = self.root / "signed-inline.pem"
        self.sources["signed-inline"] = self.sources["signed-inline"].replace(
            f"sasl.oauthbearer.assertion.private.key.file={inline_key}",
            "sasl.oauthbearer.assertion.private.key.pem=" + inline_key.read_text().replace("\n", "\\n"))
        pss_file = self.root / "signed-rsapss-key.pem"
        generated = subprocess.run(["openssl", "genpkey", "-algorithm", "RSA-PSS", "-pkeyopt", "rsa_keygen_bits:2048",
                                    "-pkeyopt", "rsa_pss_keygen_md:sha256", "-pkeyopt", "rsa_pss_keygen_mgf1_md:sha256",
                                    "-pkeyopt", "rsa_pss_keygen_saltlen:32", "-out", str(pss_file)],
                                   stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=20)
        assert generated.returncode == 0, "test-only RSA-PSS oracle generation failed"
        public = subprocess.run(["openssl", "rsa", "-in", str(pss_file), "-RSAPublicKey_out"],
                                stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=10)
        assert public.returncode == 0, "test-only RSA-PSS public oracle conversion failed"
        # OpenSSL emits PKCS#1 n/e with the nonstandard RSA-PSS PUBLIC KEY armor
        # here. Normalize only the public armor for cryptography's oracle; the
        # actual private PKCS#8 retains its restricted RSA-PSS algorithm.
        public_der = public.stdout.replace(b"RSA-PSS PUBLIC KEY", b"RSA PUBLIC KEY")
        self.keys["signed-rsapss-key"] = ("PS256", serialization.load_pem_public_key(public_der))
        self.private.append(pss_file.read_text())
        self.sources["signed-rsapss-key"] = (f"sasl.oauthbearer.token.endpoint.url={endpoint}\nsasl.oauthbearer.client.id=signed-rsapss-key\n"
                                             f"sasl.oauthbearer.assertion.algorithm=PS256\nsasl.oauthbearer.assertion.private.key.file={pss_file}\n"
                                             f"sasl.oauthbearer.assertion.claim.iss=signed-rsapss-key\nsasl.oauthbearer.assertion.claim.sub=signed-rsapss-key\n"
                                             f"sasl.oauthbearer.assertion.claim.aud={endpoint}\n")
        self.keys["assertion-file"] = ("RS256", rsa_key)
        self.file = self.root / "assertion.jwt"
        self.file.write_text(self.signed("assertion-file") + "\n")
        self.file_setting = (f"sasl.oauthbearer.token.endpoint.url={endpoint}\nsasl.oauthbearer.client.id=assertion-file\n"
                             f"sasl.oauthbearer.assertion.file={self.file}\n"
                             "sasl.oauthbearer.assertion.claim.iss=ignored-config-issuer\n"
                             "sasl.oauthbearer.assertion.private.key.file=/nonexistent/ignored-signing-key\n")
        self.sources["assertion-file"] = self.file_setting
        self.sources["jwt-bearer-file"] = self.file_setting + "sasl.oauthbearer.jwt.retriever.class=org.apache.kafka.common.security.oauthbearer.JwtBearerJwtRetriever\n"
        self.sources["jwt-bearer-signed"] = self.sources["signed-rs256"] + "sasl.oauthbearer.grant.type=urn:ietf:params:oauth:grant-type:jwt-bearer\n"
        self.java_cases.extend(["signed-rs256", "signed-es256", "signed-template", "assertion-file", "jwt-bearer-file", "jwt-bearer-signed"])

    def profile(self, name, algorithm, key, *, encrypted=False, template=False):
        self.keys[name] = (algorithm, key)
        keyfile = self.root / (name + ".pem")
        encryption = serialization.BestAvailableEncryption(self.PASSWORD.encode()) if encrypted else serialization.NoEncryption()
        keyfile.write_bytes(key.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8, encryption))
        self.private.append(keyfile.read_text())
        setting = (f"sasl.oauthbearer.token.endpoint.url={self.endpoint}\nsasl.oauthbearer.client.id={name}\n"
                   f"sasl.oauthbearer.assertion.algorithm={algorithm}\nsasl.oauthbearer.assertion.private.key.file={keyfile}\n"
                   f"sasl.oauthbearer.assertion.claim.iss={name}\nsasl.oauthbearer.assertion.claim.sub={name}\n"
                   f"sasl.oauthbearer.assertion.claim.aud={self.endpoint}\n")
        if encrypted:
            setting += f"sasl.oauthbearer.assertion.private.key.passphrase={self.PASSWORD}\n"
        if template:
            path = self.root / "template.json"
            path.write_text(json.dumps({"header": {"alg": "none", "typ": "wrong", "kid": "fixture-template"},
                                       "payload": {"iss": name, "sub": name, "aud": self.endpoint,
                                                   "iat": 0, "exp": 0, "nbf": 0, "jti": "must-be-replaced"}}))
            setting = setting.replace(f"sasl.oauthbearer.assertion.claim.iss={name}", "sasl.oauthbearer.assertion.claim.iss=overridden-config-issuer")
            setting += f"sasl.oauthbearer.assertion.template.file={path}\nsasl.oauthbearer.assertion.claim.jti.include=true\n"
        self.sources[name] = setting

    @staticmethod
    def digest(algorithm):
        return {"256": hashes.SHA256, "384": hashes.SHA384, "512": hashes.SHA512}[algorithm[-3:]]()

    def signed(self, name, *, wrong_key=False, **overrides):
        algorithm, key = self.keys[name]
        payload = {"iss": name, "sub": name, "aud": self.endpoint,
                   "iat": int(time.time()), "nbf": int(time.time()) - 60, "exp": int(time.time()) + 3600}
        payload.update(overrides)
        message = (encoded(json.dumps({"alg": algorithm, "typ": "JWT"}).encode()) + "." + encoded(json.dumps(payload).encode())).encode()
        if wrong_key:
            key = rsa.generate_private_key(public_exponent=65537, key_size=2048)
        if algorithm.startswith("RS"):
            signature = key.sign(message, padding.PKCS1v15(), self.digest(algorithm))
        elif algorithm.startswith("PS"):
            digest = self.digest(algorithm)
            signature = key.sign(message, padding.PSS(mgf=padding.MGF1(digest), salt_length=digest.digest_size), digest)
        elif algorithm.startswith("ES"):
            signature = key.sign(message, ec.ECDSA(self.digest(algorithm)))
            r, s = utils.decode_dss_signature(signature)
            size = (key.curve.key_size + 7) // 8
            signature = r.to_bytes(size, "big") + s.to_bytes(size, "big")
        else:
            signature = key.sign(message)
        value = message.decode() + "." + encoded(signature)
        self.private.append(value)
        return value

    def verify(self, form):
        grant = form.get("grant_type", [""])[0]
        if grant == "client_credentials":
            assert form.get("client_assertion_type") == ["urn:ietf:params:oauth:client-assertion-type:jwt-bearer"]
            value = form["client_assertion"][0]
        else:
            assert grant == "urn:ietf:params:oauth:grant-type:jwt-bearer"
            value = form["assertion"][0]
        self.private.append(value)
        header, payload, signature = value.split(".")
        parsed_header, claims = json.loads(decoded(header)), json.loads(decoded(payload))
        algorithm, key = self.keys[claims["iss"]]
        assert parsed_header["alg"] == algorithm
        assert parsed_header.get("typ") == "JWT"
        assert claims.get("sub") == claims["iss"] and claims.get("aud") == self.endpoint
        assert isinstance(claims["exp"], int) and claims["exp"] > time.time()
        assert claims.get("nbf", 0) <= time.time()
        if "client_id" in form:
            assert form["client_id"] == [claims["iss"]]
        message = (header + "." + payload).encode()
        signature = decoded(signature)
        public = key.public_key() if hasattr(key, "public_key") else key
        if algorithm.startswith("RS"):
            public.verify(signature, message, padding.PKCS1v15(), self.digest(algorithm))
        elif algorithm.startswith("PS"):
            digest = self.digest(algorithm)
            public.verify(signature, message, padding.PSS(mgf=padding.MGF1(digest), salt_length=digest.digest_size), digest)
        elif algorithm.startswith("ES"):
            size = (public.curve.key_size + 7) // 8
            assert len(signature) == 2 * size
            signature = utils.encode_dss_signature(int.from_bytes(signature[:size], "big"), int.from_bytes(signature[size:], "big"))
            public.verify(signature, message, ec.ECDSA(self.digest(algorithm)))
        else:
            public.verify(signature, message)
        if claims["iss"] == "signed-template":
            assert parsed_header.get("kid") == "fixture-template"
            assert uuid.UUID(claims["jti"]).version == 4
            assert claims["iat"] > 0 and claims["nbf"] > 0
        return claims["sub"], algorithm, grant

    def negatives(self):
        wrong = self.root / "wrong-signature.jwt"
        wrong.write_text(self.signed("assertion-file", wrong_key=True))
        expired = self.root / "expired.jwt"
        expired.write_text(self.signed("assertion-file", exp=1))
        audience = self.root / "wrong-audience.jwt"
        audience.write_text(self.signed("assertion-file", aud="wrong-audience"))
        empty = self.root / "empty.jwt"
        empty.write_text("")
        invalid_key = self.root / "malformed-key.pem"
        invalid_key.write_text("PRIVATE-MALFORMED-KEY")
        malformed = self.root / "malformed-template.json"
        malformed.write_text('{"PRIVATE-INVALID-TEMPLATE"')
        self.private.append("PRIVATE-INVALID-TEMPLATE")
        return {
            "assertion-wrong-signature": self.file_setting.replace(str(self.file), str(wrong)),
            "assertion-expired": self.file_setting.replace(str(self.file), str(expired)),
            "assertion-wrong-audience": self.file_setting.replace(str(self.file), str(audience)),
            "assertion-empty-file": self.file_setting.replace(str(self.file), str(empty)),
            "assertion-missing-file": self.file_setting.replace(str(self.file), str(self.root / "missing.jwt")),
            "assertion-wrong-key-password": self.sources["signed-encrypted"].replace(self.PASSWORD, "synthetic-wrong-key-password"),
            "assertion-wrong-key-type": self.sources["signed-rs256"].replace("assertion.algorithm=RS256", "assertion.algorithm=ES256"),
            "assertion-malformed-template": self.sources["signed-rs256"] + f"sasl.oauthbearer.assertion.template.file={malformed}\n",
            "assertion-malformed-key": self.sources["signed-rs256"].replace(str(self.root / "signed-rs256.pem"), str(invalid_key)),
            "assertion-unsupported-algorithm": self.sources["signed-rs256"].replace("assertion.algorithm=RS256", "assertion.algorithm=none"),
            "assertion-conflicting-grant": self.sources["signed-rs256"] + "sasl.oauthbearer.jwt.retriever.class=org.apache.kafka.common.security.oauthbearer.JwtBearerJwtRetriever\nsasl.oauthbearer.grant.type=client_credentials\n",
            "assertion-unsupported-retriever": self.sources["signed-rs256"] + "sasl.oauthbearer.jwt.retriever.class=PRIVATE-UNSUPPORTED-RETRIEVER\n",
        }
