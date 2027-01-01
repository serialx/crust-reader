"""Exercise the held web client's short PUT boundary over real loopback sockets."""
import concurrent.futures
from contextlib import redirect_stderr, redirect_stdout
import http.client
import io
import json
import subprocess
from pathlib import Path
import socket
import struct
import sys
import tempfile
import threading
import types
import unittest
from unittest.mock import patch

# The staged launch module loads emulator configuration at import time.
with patch.dict(sys.modules, launch=types.ModuleType('launch')):
    from lane_kit import web


class WebSides(unittest.TestCase):
    def run_web(self, folder, *options, reference=False):
        case = 'x3-calibre-held3'
        calls = []

        def guest(path, mode, board, build, split, chunk):
            path.mkdir(parents=True)
            calls.append((path.name, mode, board, build.name, split, chunk))
            return dict(shots=[], cs=1)

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / 'inputs').mkdir()
            (root / 'inputs/handoff-35-final-web.tsv').write_text('case\nx3-settings-held1\n' + case + '\n')
            env = {'REFONLY': '1'} if reference else {}
            with patch.object(web, 'D', root, create=True), patch.object(web, 'test', guest), \
                    patch.object(web.os, 'environ', env), redirect_stdout(io.StringIO()), redirect_stderr(io.StringIO()):
                web.main([folder, case, *options])
            self.assertEqual(len(json.loads((root / folder / case / 'pair.json').read_text())), len(calls))
        return calls

    def test_paths_and_explicit_counts(self):
        pair = [('old', 'calibre', 'x3', 'ref-ui', False, True), ('new', 'calibre', 'x3', 'ui', False, True)]
        for folder in ['runs', 'controls/p4', 'uncontrolled']:
            self.assertEqual(self.run_web(folder), pair)
            self.assertEqual(self.run_web(folder, reference=True), pair[:1])
        refs = ['old', 'ref2', 'ref3']
        for count, expected in enumerate([['old'], ['old', 'new'], refs, refs + ['new']], 1):
            rows = self.run_web('runs', '--sides', str(count), reference=count == 3)
            self.assertEqual([row[0] for row in rows], expected)
        for count in [0, 2, 4, 5]:
            with self.assertRaises(SystemExit) as error:
                self.run_web('runs', '--sides', str(count), reference=True)
            self.assertEqual(error.exception.code, 2)


class HeldWeb(unittest.TestCase):
    def exercise(self, replies, held=True, other=False, broken=False):
        pipe = broken
        requests = []
        notes = []
        with tempfile.TemporaryDirectory() as folder, socket.socket() as server:
            server.bind(('127.0.0.1', 0))
            server.listen()
            server.settimeout(2)

            def serve():
                for reply in replies:
                    client, _ = server.accept()
                    with client:
                        client.settimeout(2)
                        data = b''
                        while b'\r\n\r\n' not in data:
                            block = client.recv(4096)
                            if not block:
                                raise ValueError('short request')
                            data += block
                        requests.append(data)
                        if reply == 'ok':
                            client.sendall(b'HTTP/1.1 404 Missing\r\nContent-Length: 0\r\n\r\n')
                        elif reply != 'eof':
                            if reply == 'partial':
                                client.sendall(b'H')
                                # Wait for the client to see the byte before resetting.
                                self.assertTrue(seen.wait(2))
                            client.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack('ii', 1, 0))

            seen = threading.Event()

            class Client(socket.socket):
                def recv(self, *args):
                    data = super().recv(*args)
                    if data:
                        seen.set()
                    return data

            def connect():
                nonlocal broken
                if broken:
                    broken = False
                    raise BrokenPipeError
                client = Client()
                client.settimeout(2)
                client.connect(server.getsockname())
                return client

            with concurrent.futures.ThreadPoolExecutor(1) as pool, patch.object(web, 'connect', connect):
                worker = pool.submit(serve)
                try:
                    if other:
                        web.request('GET', '/api/files')
                    else:
                        result = web.after_short_put(Path(folder), 'x3-settings-held1', held, notes)
                        self.assertEqual(result[2], 404)
                finally:
                    worker.result()
                    self.assertEqual(len(requests), len(replies))
                    self.assertEqual(len(set(requests)), 1)
                    self.assertEqual(len(notes), int(pipe or (held and not other and replies[0] == 'reset')))
                    if notes:
                        self.assertEqual(notes, ['web/x3-settings-held1 GET /incomplete.txt: forwarder reset, repeated'])
                        self.assertIn(notes[0], (Path(folder) / 'client.log').read_text())

    def test_first_reset_repeated_once(self):
        self.exercise(['reset', 'ok'])

    def test_other_request(self):
        with self.assertRaises(ConnectionResetError):
            self.exercise(['reset'], other=True)

    def test_split(self):
        with self.assertRaises(ConnectionResetError):
            self.exercise(['reset'], held=False)

    def test_partial_response(self):
        with self.assertRaises(ConnectionResetError):
            self.exercise(['partial'])

    def test_two_resets(self):
        with self.assertRaises(ConnectionResetError):
            self.exercise(['reset', 'reset'])

    def test_broken_pipe(self):
        self.exercise(['ok'], broken=True)

    def test_eof_is_not_a_reset(self):
        with self.assertRaises(http.client.RemoteDisconnected):
            self.exercise(['eof'])

    def test_report_preserves_reply_comparison(self):
        with tempfile.TemporaryDirectory() as folder:
            roots = [Path(folder) / side for side in ('parent', 'candidate')]
            command = [sys.executable, Path(__file__).parent / 'lane_kit/lanes.py', 'compare', *roots]
            report = dict(case='web/x3-settings-held1', timing=[], heap=[], calls=[['GET', '/incomplete.txt', 404]])
            note = 'web/x3-settings-held1 GET /incomplete.txt: forwarder reset, repeated'
            for root in roots:
                path = root / 'results/web+x3-settings-held1.json'
                path.parent.mkdir(parents=True)
                path.write_text(json.dumps(report))
                report['forwarder_notes'] = [note]
            output = subprocess.check_output(command, text=True)
            self.assertIn('candidate ' + note, output)
            report['calls'][0][2] = 200
            path.write_text(json.dumps(report))
            bad = subprocess.run(command, capture_output=True, text=True)
            self.assertEqual(bad.returncode, 1)
            self.assertIn('DIFFERS calls', bad.stdout)
