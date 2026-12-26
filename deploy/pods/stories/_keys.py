"""Keys made for one run with openssl, and what they sign."""

import base64
import hashlib
import json
import os
import subprocess
import tempfile


def b64(data):
    return base64.urlsafe_b64encode(data).decode().rstrip("=")


def openssl(*words, data=None):
    return subprocess.run(["openssl", *words], input=data, check=True, capture_output=True).stdout


class Key:
    """An RSA or P-256 key that is gone when the test ends."""

    def __init__(self, kind):
        self.kind, self.folder = kind, tempfile.TemporaryDirectory()
        self.file = os.path.join(self.folder.name, "key.pem")
        if kind == "rsa":
            openssl("genrsa", "-out", self.file, "2048")
        else:
            openssl("ecparam", "-name", "prime256v1", "-genkey", "-noout", "-out", self.file)

    def sign(self, data):
        return openssl("dgst", "-sha256", "-sign", self.file, data=data)

    def point(self):
        """The two halves of a P-256 public key."""
        der = openssl("ec", "-in", self.file, "-pubout", "-outform", "DER")
        return der[-64:-32], der[-32:]

    def jwk(self):
        modulus = openssl("rsa", "-in", self.file, "-noout", "-modulus").decode().strip().split("=")[1]
        return {"kty": "RSA", "kid": "this-run", "alg": "RS256", "use": "sig", "n": b64(bytes.fromhex(modulus)), "e": "AQAB"}

    def jwt(self, claims):
        signed = ".".join(b64(json.dumps(part).encode()) for part in ({"alg": "RS256", "kid": "this-run", "typ": "JWT"}, claims))
        return f"{signed}.{b64(self.sign(signed.encode()))}"


def claims_of(jwt):
    """What a JWT says. Nothing is checked."""
    return [json.loads(base64.urlsafe_b64decode(part + "=" * (-len(part) % 4))) for part in jwt.split(".")[:2]]


def cbor(value):
    """The little of CBOR that a passkey needs."""

    def head(kind, n):
        return bytes([kind << 5 | n]) if n < 24 else bytes([kind << 5 | 24, n]) if n < 256 else bytes([kind << 5 | 25]) + n.to_bytes(2, "big")

    if isinstance(value, dict):
        return head(5, len(value)) + b"".join(cbor(k) + cbor(v) for k, v in value.items())
    if isinstance(value, bytes):
        return head(2, len(value)) + value
    if isinstance(value, str):
        return head(3, len(value.encode())) + value.encode()
    return head(0, value) if value >= 0 else head(1, -1 - value)


class Passkey:
    """A pretend authenticator: answers what a browser would after a fingerprint."""

    def __init__(self, origin, site="localhost"):
        self.key, self.id, self.count = Key("ec"), os.urandom(16), 0
        self.origin, self.site = origin, site

    def answer(self, kind, challenge, flags):
        said = json.dumps({"type": kind, "challenge": challenge, "origin": self.origin, "crossOrigin": False}).encode()
        seen = hashlib.sha256(self.site.encode()).digest() + bytes([flags]) + self.count.to_bytes(4, "big")
        return said, seen

    def credential(self, response):
        return {"id": b64(self.id), "rawId": b64(self.id), "type": "public-key", "clientExtensionResults": {},
                "authenticatorAttachment": "platform", "response": response}

    def create(self, options):
        said, seen = self.answer("webauthn.create", options["challenge"], 0x45)
        x, y = self.key.point()
        seen += bytes(16) + len(self.id).to_bytes(2, "big") + self.id + cbor({1: 2, 3: -7, -1: 1, -2: x, -3: y})
        return self.credential({
            "clientDataJSON": b64(said), "transports": ["internal"],
            "attestationObject": b64(cbor({"fmt": "none", "attStmt": {}, "authData": seen}))})

    def get(self, options):
        self.count += 1
        said, seen = self.answer("webauthn.get", options["challenge"], 0x05)
        return self.credential({
            "clientDataJSON": b64(said), "authenticatorData": b64(seen), "userHandle": None,
            "signature": b64(self.key.sign(seen + hashlib.sha256(said).digest()))})
