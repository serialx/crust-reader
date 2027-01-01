"""Exercise the product's hop bound, a TCP reset and a short write."""
import socket
import struct
import time

with socket.socket() as server:
    server.bind(("localhost", 0))
    server.settimeout(5)
    server.listen()
    print(server.getsockname()[1], flush=True)
    for path in ["redirect"] * 6 + ["reset", "reset", "full"]:
        conn, _ = server.accept()
        with conn:
            conn.settimeout(5)
            wire = bytearray()
            while b"\r\n\r\n" not in wire:
                data = conn.recv(1024)
                assert data and len(wire) < 8192
                wire.extend(data)
            assert wire.startswith(f"GET /{path} HTTP/1.1\r\n".encode())
            if path == "redirect":
                conn.sendall(b"HTTP/1.1 302 Found\r\nLocation: /redirect\r\nContent-Length: 0\r\n\r\n")
            elif path == "full":
                conn.sendall(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nbook")
            elif b"Range:" not in wire:
                conn.sendall(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nbo")
                # Give the application time to consume those bytes before RST.
                time.sleep(0.05)
                conn.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack("ii", 1, 0))
            else:
                assert b"\r\nRange: bytes=2-\r\n" in wire
                conn.sendall(b"HTTP/1.1 206 Partial\r\nContent-Range: bytes 2-3/4\r\nContent-Length: 2\r\n\r\nok")
