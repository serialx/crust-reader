"""Compare release and Rust requests in memory. Never report headers or bodies."""
import http.server
import os
import subprocess
import sys
import threading
import time


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        self.server.trace.append((self.requestline, tuple(self.headers.raw_items()), body))
        i = (len(self.server.trace) - 1) % 7
        if len(self.server.trace) == 9:
            # Stay silent until the SDK closes its connection on the 15 s deadline.
            self.connection.settimeout(30)
            start = time.monotonic()
            if not self.connection.recv(1):
                self.server.deadlines.append(time.monotonic() - start)
            return
        if i in (0, 2):
            response = b'{"sync_version":2}'
        elif i == 5:
            response = b'{"cursor":18446744073709551615,"more":true,"items":[{"id":"other","deleted":1}]}'
        elif i == 6:
            response = b'{"cursor":18446744073709551615,"more":false,"items":[]}'
        else:
            response = b'{"accepted":1}'
        self.send_response(500 if i == 1 else 200)
        self.send_header("Content-Length", str(len(response)))
        self.send_header("Connection", "close")
        self.end_headers()
        self.wfile.write(response)

    do_PUT = do_GET


with http.server.HTTPServer(("127.0.0.1", 0), Handler) as server:
    threading.Thread(target=server.serve_forever, daemon=True).start()
    server.deadlines = []
    traces = []
    writes = []
    for client in sys.argv[1:]:
        server.trace = []
        env = dict(os.environ, NOTES_PORT=str(server.server_port))
        writes.append(subprocess.check_output([client], env=env, timeout=90))
        traces.append(server.trace)
    server.shutdown()
    assert len(server.deadlines) == 2 and all(14 < seconds < 19 for seconds in server.deadlines)
    assert len(writes[0]) > 4096 and writes[0] == writes[1]
    old, new = traces
    assert len(old) == 14 and old == new
    assert "cursor=18446744073709551615" in new[6][0]
    assert new[1] == new[3] and new[8] == new[10]
    for i in range(3):
        altered = list(new)
        row = list(altered[3])
        row[i] = None
        altered[3] = tuple(row)
        assert old != altered
    print("14 requests and clipping writes matched. Timeout seconds", server.deadlines)
