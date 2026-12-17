"""Compute expected values independently and exercise the reader and SDK leaves."""

import base64
import json
import struct
import subprocess
import sys
import zipfile
import zlib
from hashlib import sha1, sha256
from pathlib import Path

from cryptography.hazmat.primitives import hashes
from cryptography.hazmat.primitives import serialization as ser
from cryptography.hazmat.primitives.asymmetric import padding, x25519
from cryptography.hazmat.primitives.ciphers import Cipher, algorithms, modes
from cryptography.hazmat.primitives.ciphers.aead import AESGCM
from cryptography.hazmat.primitives.kdf.hkdf import HKDF
from server import certificate


def private(key):
    return key.private_bytes(ser.Encoding.DER, ser.PrivateFormat.PKCS8, ser.NoEncryption())


def crypto(args, folder):
    def put(name, data):
        (folder / name).write_bytes(data)

    def read(name):
        return (folder / name).read_bytes()

    def record(version, n):
        aad = b"FIBK" + (b"\x01" if version == 1 else bytes([2, n])) + struct.pack("<q", 12345)
        nonce = bytes(range(12))
        kek = sha256(b"book-key:" + key).digest()
        return aad + nonce + AESGCM(kek).encrypt(nonce, key[:n], aad)

    generator = Path(__file__).resolve().parents[1] / "reader_protection/generate.py"
    subprocess.run([sys.executable, generator, folder], check=True)
    with zipfile.ZipFile(folder / "protected.epub") as epub:
        put("chapter", epub.read("OPS/chapter.xhtml"))
    message = b"public-test-data"
    key, iv = bytes(range(32)), bytes(range(16, 32))
    padded = message + bytes([16]) * 16
    put("key", key)
    put("iv", iv)
    put("message", message)
    put("padded", padded)
    for n in [16, 32]:
        enc = Cipher(algorithms.AES(key[:n]), modes.CBC(iv)).encryptor()
        put(f"cbc{n * 8}", enc.update(padded) + enc.finalize())

    def xmlenc(plain, secret):
        # XML Encryption accepts arbitrary fill before the final count byte.
        pad = 16 - len(plain) % 16
        enc = Cipher(algorithms.AES(secret), modes.CBC(iv)).encryptor()
        return iv + enc.update(plain + b"x" * (pad - 1) + bytes([pad])) + enc.finalize()

    def blob(plain):
        return base64.b64encode(xmlenc(plain, sha256(b"fixture").digest())).decode()

    put(
        "license",
        json.dumps(
            {
                "id": "test",
                "encryption": {
                    "user_key": {"key_check": blob(b"test")},
                    "content_key": {"encrypted_value": blob(key)},
                },
            }
        ).encode(),
    )
    with (
        zipfile.ZipFile(folder / "protected.epub") as src,
        zipfile.ZipFile(folder / "aes256.epub", "w") as dst,
    ):
        for name in src.namelist():
            data = src.read(name)
            if name == "OPS/chapter.xhtml":
                data = xmlenc(zlib.compress(read("chapter.xhtml"), wbits=-15), key)
            elif name == "META-INF/encryption.xml":
                data = data.replace(b"aes128-cbc", b"aes256-cbc")
            dst.writestr(name, data)
    put("legacy", record(1, 16))
    # RFC 7748 section 6.1. Raw X25519 encodings are little endian.
    put("alice", bytes.fromhex("77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a"))
    put("bob", bytes.fromhex("de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f"))
    shared = bytes.fromhex("4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742")
    put("info", b"lcp-key-wrap")
    derived = HKDF(hashes.SHA256(), 32, None, read("info")).derive(shared)
    put("wrapped", AESGCM(derived).encrypt(iv[:12], key, None))

    signing, cert = certificate(folder, bits=1024)
    put("signing", private(signing))
    put("digest", sha1(message).digest())
    put("raw", message.rjust(128, b"\0"))
    # Select both legacy PBEs explicitly. OpenSSL defaults vary by version.
    subprocess.run(
        [
            "openssl",
            "pkcs12",
            "-export",
            "-legacy",
            "-keypbe",
            "PBE-SHA1-3DES",
            "-certpbe",
            "PBE-SHA1-RC2-40",
            "-macalg",
            "sha1",
            "-in",
            "cert.pem",
            "-inkey",
            "key.pem",
            "-passout",
            "pass:public",
            "-out",
            "bundle",
        ],
        cwd=folder,
        check=True,
    )
    recipient, large_cert = certificate(folder, bits=4096)
    put("cert4096", large_cert.public_bytes(ser.Encoding.DER))
    subprocess.run([args.probe, "crypto"], cwd=folder, check=True, timeout=30)

    def raw_rsa(block):
        params = signing.private_numbers()
        return pow(int.from_bytes(block, "big"), params.d, params.public_numbers.n).to_bytes(128, "big")

    generated = ser.load_der_private_key(read("pkcs8"), None)
    generated_pub = generated.public_key().public_bytes(
        ser.Encoding.DER, ser.PublicFormat.SubjectPublicKeyInfo
    )
    xkey = x25519.X25519PrivateKey.from_private_bytes(read("priv"))
    expected = {
        "sha1": sha1(message).digest(),
        "sha256": sha256(message).digest(),
        "plugin": sha256(key + message).digest(),
        "aesenc": read("cbc128"),
        "sdkenc": read("cbc128"),
        "aesdec": padded,
        "aes256": padded,
        "v2-16": record(2, 16),
        "v2-32": record(2, 32),
        "chapter128": read("chapter.xhtml"),
        "chapter256": read("chapter.xhtml"),
        "basic": key,
        "unlock": key,
        "shared": shared,
        "derived": derived,
        "unwrapped": key,
        "pub": xkey.public_key().public_bytes_raw(),
        "private": raw_rsa(read("raw")),
        "signature": raw_rsa(b"\0\1" + b"\xff" * 105 + b"\0" + read("digest")),
        "spki": generated_pub,
        "pkcs8": private(generated),
        "extracted": private(signing),
        "cert": cert.public_bytes(ser.Encoding.DER),
    }
    for name, answer in expected.items():
        if read(name) != answer:
            raise AssertionError(name + " known answer mismatch")
    plain = read("plain")
    if not 1 <= plain[-1] <= 16 or plain[-plain[-1] :] != bytes([plain[-1]]) * plain[-1]:
        raise AssertionError("chapter padding mismatch")
    checks = {
        "chapter": zlib.decompress(plain[: -plain[-1]], wbits=-15) == read("chapter.xhtml"),
        "random": len(read("random")) == 32 and any(read("random")),
        "keygen": generated.key_size == 1024 and generated.public_key().public_numbers().e == 65537,
        "pubencrypt": recipient.decrypt(read("cipher"), padding.PKCS1v15()) == message,
    }
    for name, ok in checks.items():
        if not ok:
            raise AssertionError(name + " failed")
    print(f"{len(expected)} byte comparisons and {len(checks)} decoded or structural checks passed")
