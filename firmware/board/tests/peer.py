"""One private loopback listener. Only its ephemeral port goes to stdout."""
from pathlib import Path
import socket
import ssl
import subprocess
import tempfile


def main():
    with tempfile.TemporaryDirectory() as tmp, socket.socket() as server:
        cert, key = (Path(tmp) / name for name in ("server.pem", "server.key"))
        subprocess.run(["openssl", "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:P-256",
                        "-nodes", "-days", "1", "-subj", "/CN=fixture", "-keyout", key, "-out", cert],
                       check=True, stderr=subprocess.DEVNULL)
        server.bind(("127.0.0.1", 0))
        server.listen()
        server.settimeout(8)
        print(server.getsockname()[1], flush=True)
        for version in [ssl.TLSVersion.TLSv1_3, ssl.TLSVersion.TLSv1_2, ssl.TLSVersion.TLSv1_2]:
            ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
            ctx.minimum_version = ctx.maximum_version = version
            ctx.load_cert_chain(cert, key)
            with server.accept()[0] as raw, ctx.wrap_socket(raw, server_side=True) as conn:
                conn.settimeout(4)
                assert conn.recv(1024) == b"GET /fixture HTTP/1.0\r\n\r\n"
                conn.sendall(b"HTTP/1.0 200 OK\r\nContent-Length: 4\r\n\r\nbook")
        with server.accept()[0] as peer:
            peer.sendall(b"not a TLS record")


if __name__ == "__main__":
    main()
