"""One local listener per script. Nothing here resolves the HTTP or TLS hostname."""

import json
import re
import socket
import ssl
import subprocess
import threading
from datetime import UTC, datetime, timedelta

from cryptography import x509
from cryptography.hazmat.primitives import hashes
from cryptography.hazmat.primitives import serialization as ser
from cryptography.hazmat.primitives.asymmetric import ec, rsa


def certificate(folder, kind="rsa", name="reader.test", expired=False, bits=2048):
    key = rsa.generate_private_key(65537, bits) if kind == "rsa" else ec.generate_private_key(ec.SECP256R1())
    subject = x509.Name([x509.NameAttribute(x509.NameOID.COMMON_NAME, name)])
    now = datetime.now(UTC)
    cert = (
        x509.CertificateBuilder()
        .subject_name(subject)
        .issuer_name(subject)
        .public_key(key.public_key())
        .serial_number(1)
        .not_valid_before(now - timedelta(days=2))
        .not_valid_after(now + timedelta(days=-1 if expired else 1))
        .add_extension(x509.SubjectAlternativeName([x509.DNSName(name)]), False)
        .sign(key, hashes.SHA256())
    )
    (folder / "key.pem").write_bytes(
        key.private_bytes(ser.Encoding.PEM, ser.PrivateFormat.PKCS8, ser.NoEncryption())
    )
    (folder / "cert.pem").write_bytes(cert.public_bytes(ser.Encoding.PEM))
    return key, cert


def context(folder, version="both", **cert_options):
    certificate(folder, **cert_options)
    ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    if version != "both":
        ctx.minimum_version = ctx.maximum_version = getattr(ssl.TLSVersion, version)
    ctx.load_cert_chain(folder / "cert.pem", folder / "key.pem")
    ctx.num_tickets = 0
    return ctx


def ids(data):
    return [data[i : i + 2].hex() for i in range(0, len(data), 2)]


def hello(data):
    # Handshake header, legacy version, random, session ID, suites, compression.
    pos = 38

    def vector(width):
        nonlocal pos
        n = int.from_bytes(data[pos : pos + width], "big")
        pos += width + n
        return data[pos - n : pos]

    vector(1)
    ciphers = ids(vector(2))
    vector(1)
    end = pos + 2 + int.from_bytes(data[pos : pos + 2], "big")
    pos += 2
    ext = {}
    while pos < end:
        code = int.from_bytes(data[pos : pos + 2], "big")
        pos += 2
        ext[code] = vector(2)
    shares = ext.get(51, b"")[2:]
    groups = []
    while shares:
        groups.append(shares[:2].hex())
        shares = shares[4 + int.from_bytes(shares[2:4], "big") :]
    return {
        "legacy": data[4:6].hex(),
        "versions": ids(ext.get(43, b"")[1:]),
        "ciphers": ciphers,
        "extensions": list(ext),
        "groups": ids(ext.get(10, b"")[2:]),
        "shares": groups,
        "sni": ext.get(0, b"")[5:].decode("ascii"),
        "alpn": ext.get(16, b"").hex(),
        "mfl": ext.get(1, b"").hex(),
    }


def reply(code=200, body=b"ok", headers=b"", length=None):
    size = len(body) if length is None else length
    return f"HTTP/1.1 {code} Test\r\nContent-Length: {size}\r\n".encode() + headers + b"\r\n" + body


def request(stream):
    lines = []
    while True:
        line = stream.readline(65536)
        if not line:
            if lines:
                raise ValueError("partial request header")
            return None
        lines.append(line)
        if line == b"\r\n":
            break
    header = b"".join(lines)
    size = re.search(rb"(?im)^Content-Length: *(\d+)", header)
    return (header + (stream.read(int(size[1])) if size else b"")).decode("latin1")


def peek_hello(sock):
    # These policies decide whether to accept before delegating to a TLS library.
    sock.setblocking(True)
    try:
        header = sock.recv(5, socket.MSG_PEEK | socket.MSG_WAITALL)
        size = int.from_bytes(header[3:5], "big")
        return hello(sock.recv(size + 5, socket.MSG_PEEK | socket.MSG_WAITALL)[5:])
    finally:
        sock.settimeout(5)


def exchange(binary, kind, url, script, ctx, mode="normal", folder=None):
    requests, hellos, sessions, errors, records = [], [], [], [], []
    done = threading.Event()

    def observe(conn, direction, version, content_type, msg_type, data):
        if direction == "read" and content_type == 22 and msg_type == 1:
            hellos.append(hello(data))
        if direction == "write" and content_type == 256 and data[0] == 23:
            records.append(int.from_bytes(data[3:5], "big"))

    def serve():
        try:
            ctx._msg_callback = observe
            count = 0
            while not done.is_set():
                try:
                    sock, _ = listener.accept()
                except TimeoutError:
                    continue
                with sock:
                    count += 1
                    sock.settimeout(5)
                    tls = sock.recv(1, socket.MSG_PEEK) == b"\x16"
                    if tls and mode in ("retry", "close", "small", "large"):
                        offer = peek_hello(sock)
                        if (
                            mode == "close"
                            or (mode == "retry" and "0304" in offer["versions"])
                            or (mode == "small" and offer["mfl"] != "03")
                        ):
                            hellos.append(offer)
                            continue
                        if mode == "large":
                            hellos.append(offer)
                            proc = subprocess.run(
                                [binary.parent / "large"],
                                stdin=sock,
                                cwd=folder,
                                capture_output=True,
                                check=True,
                                timeout=7,
                            )
                            version, cipher, reused, longest = json.loads(proc.stdout)
                            sessions.append([version, cipher, reused])
                            records.append(longest)
                            continue
                    try:
                        connection = ctx.wrap_socket(sock, server_side=True) if tls else sock
                    except (ssl.SSLError, ConnectionResetError):
                        if mode == "normal":
                            raise
                        continue
                    with connection as conn, conn.makefile("rb") as stream:
                        if tls:
                            sessions.append([conn.version(), conn.cipher()[0], conn.session_reused])
                        while (wire := request(stream)) is not None:
                            requests.append([count, "tls" if tls else "plain", wire])
                            if len(requests) > len(script):
                                raise ValueError(f"unexpected request {wire!r}")
                            action = script[len(requests) - 1]
                            if action == "stall":
                                if not done.wait(3):
                                    raise TimeoutError("client did not expire its header deadline")
                                break
                            if action == "drop":
                                break
                            if isinstance(action, tuple):
                                # Force end-of-stream after a short or close-delimited reply.
                                conn.sendall(action[0])
                                break
                            conn.sendall(action)
        except (ConnectionResetError, BrokenPipeError):
            if not requests:
                errors.append("reset before request")
        except Exception as exc:  # noqa: BLE001 - propagate thread failures to the test
            errors.append(exc)

    with socket.socket() as listener:
        listener.bind(("127.0.0.1", 0))
        listener.listen()
        listener.settimeout(0.02)
        thread = threading.Thread(target=serve, daemon=True)
        thread.start()
        try:
            result = subprocess.run(
                [binary, str(listener.getsockname()[1]), kind, url]
                + (["stall"] if "stall" in script else []),
                capture_output=True,
                check=False,
                timeout=12,
            )
        finally:
            done.set()
            thread.join(6)
    if thread.is_alive() or errors or result.returncode:
        raise RuntimeError((kind, errors, result.returncode, result.stderr.decode()))
    status, sep, body = result.stdout.partition(b"\n")
    if not sep:
        raise ValueError(result.stdout)
    return {"requests": requests, "result": status.decode(), "body": body.decode("latin1")}, {
        "hellos": hellos,
        "sessions": sessions,
        "max_encrypted_record": max(records, default=0),
    }
