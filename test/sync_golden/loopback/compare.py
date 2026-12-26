"""Compare complete HTTP requests without disclosing their contents on failure."""
import socket
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor


def capture(binary, method, fault):
    records = []
    with socket.socket() as listener, ThreadPoolExecutor(1) as pool:
        listener.bind(("127.0.0.1", 0))
        listener.listen()
        listener.settimeout(3)
        port = str(listener.getsockname()[1])
        job = pool.submit(subprocess.run, [binary, port, method, fault],
                          capture_output=True, timeout=6, check=True)
        while not job.done():
            try:
                sock, _ = listener.accept()
            except TimeoutError:
                break
            with sock, sock.makefile("rb") as stream:
                sock.settimeout(3)
                lines = []
                size = 0
                while True:
                    line = stream.readline()
                    if not line:
                        raise AssertionError("missing HTTP header")
                    lines.append(line)
                    if line.lower().startswith(b"content-length:"):
                        size = int(line.split(b":")[1])
                    if line == b"\r\n":
                        break
                records.append(b"".join(lines) + stream.read(size))
                if fault == "timeout":
                    job.result()
                    break
                code = int(fault) if fault.isdecimal() else 200
                body = (b'{"progress":"/body[1]/DocFragment[2]/body[1]/p",'
                        b'"position":{"xpath":"/body[1]/DocFragment[1]/body[1]"}}')
                if fault == "bad":
                    body = b"not JSON"
                length = len(body)
                if fault == "cut":
                    body = body[:12]
                sock.sendall(f"HTTP/1.1 {code} Test\r\nContent-Length: {length}\r\n"
                             "Connection: close\r\n\r\n".encode() + body)
            listener.settimeout(.05)
        output = job.result().stdout
    if len(records) != 1:
        raise AssertionError("unexpected request count")
    return records, output


def compare(old, new):
    if old != new:
        raise AssertionError("request or response differs")


for method in ("auth", "create", "get", "put"):
    for fault in ("200", "401", "503", "timeout", "cut", "bad"):
        old, new = (capture(binary, method, fault) for binary in sys.argv[1:])
        compare(old, new)
        if method == "get":
            expected = {"200": 0, "401": 3, "503": 4, "timeout": 2, "cut": 5, "bad": 5}
            if int(new[1].split()[0]) != expected[fault]:
                raise AssertionError("unexpected GET result for " + fault)
        try:
            compare(old, ([new[0][0] + b"!"], new[1]))
        except AssertionError:
            continue
        raise AssertionError("missed planted wire change")
