"""HTTP, WebDAV, WebSocket and discovery clients for the Mac handler fixture."""
from contextlib import contextmanager
import gzip
from http.client import HTTPConnection
import json
from pathlib import Path
import socket
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / 'test/web_wire'))
import run

HOST = '127.0.0.1'


@contextmanager
def reader(mode):
    with subprocess.Popen([Path(sys.argv[1]) / 'production', mode],
                          stdout=subprocess.PIPE, text=True) as p:
        try:
            ports = dict(tuple(map(int, p.stdout.readline().split())) for _ in range(3))
            assert ports.keys() == {80, 81, 8134}
            yield ports
            assert p.poll() is None
        finally:
            p.terminate()
            p.wait(5)


def request(ports, verb, path, data=None, headers=None, code=200, chunked=False):
    c = HTTPConnection(HOST, ports[80], timeout=4)
    try:
        c.request(verb, path, data, headers or {}, encode_chunked=chunked)
        r = c.getresponse()
        b = r.read()
        assert r.status == code, (verb, path, r.status, len(b))
        return b, r.headers
    finally:
        c.close()


def dav(ports):
    path = '/books/roundtrip.epub'
    data = bytes(range(256)) * 24
    request(ports, 'PUT', path, [data], code=411, chunked=True)
    request(ports, 'GET', path, code=404)
    request(ports, 'PUT', path, data, code=201)
    assert request(ports, 'GET', path)[0] == data
    # The product ignores Range on DAV. Check the complete entity.
    assert request(ports, 'GET', path, headers={'Range': 'bytes=2-5'})[0] == data
    xml, _ = request(ports, 'PROPFIND', path, headers={'Depth': '0'}, code=207)
    assert b'roundtrip.epub' in xml
    request(ports, 'DELETE', path, code=204)
    request(ports, 'GET', path, code=404)


def upload(ports):
    payload = bytes(range(256)) * 32
    with socket.create_connection((HOST, ports[80]), timeout=3) as client:
        client.sendall(run.upload(payload=payload)[:5000])
        client.shutdown(socket.SHUT_WR)
        client.recv(1024)
    data = subprocess.check_output(['curl', '-fsS', '--noproxy', '*', '--max-time', '5',
                                    '-F', 'file=@-;filename=test.epub',
                                    f'http://{HOST}:{ports[80]}/upload?path=/'], input=payload)
    assert b'File uploaded successfully' in data
    path = '/download?path=/test.epub'
    assert request(ports, 'GET', path)[0] == payload
    # A browser may retry with Range. This endpoint, like DAV, returns 200
    # and the complete entity even when the range begins beyond EOF.
    for value in ('bytes=0-1', 'bytes=-17', 'bytes=1234-', 'bytes=99999-99999'):
        body, h = request(ports, 'GET', path, headers={'Range': value})
        assert body == payload and 'Content-Range' not in h
    request(ports, 'POST', '/upload?path=/', [b'abc'], code=411, chunked=True)
    assert request(ports, 'GET', path)[0] == payload


def websocket(ports):
    headers = next(row[1] for row in run.ws_cases() if row[0] == 'handshake')
    connect = lambda: socket.create_connection((HOST, ports[81]), timeout=4)
    with connect() as one, connect() as two:
        for stream in (one, two):
            stream.sendall(headers)
            assert b'101 Switching' in stream.recv(1024)
        with connect() as extra:
            assert extra.recv(1) == b''
        one.sendall(run.frame(1, b'START:calibre.epub:3:/'))
        assert b'READY' in one.recv(1024)
        one.sendall(run.frame(2, b'abc'))
        data = b''
        while b'DONE' not in data:
            part = one.recv(1024)
            assert part
            data += part
        assert b'PROGRESS:3:3' in data
        assert request(ports, 'GET', '/calibre.epub')[0] == b'abc'


def checks():
    with reader('station') as ports:
        page, h = request(ports, 'GET', '/')
        assert h['Content-Encoding'] == 'gzip' and gzip.decompress(page)
        assert not request(ports, 'GET', '/', headers={'If-None-Match': h['ETag']}, code=304)[0]
        assert json.loads(request(ports, 'GET', '/api/status')[0])['mode'] == 'STA'
        assert json.loads(request(ports, 'GET', '/api/settings')[0])
        dav(ports)
        upload(ports)
        with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as d:
            d.settimeout(3)
            d.sendto(b'hello', (HOST, ports[8134]))
            assert d.recv(128).endswith(b');81')
        websocket(ports)
    with reader('ap') as ports:
        _, h = request(ports, 'GET', '/', headers={'Host': 'foreign.example'}, code=302)
        assert h['Location'].startswith('http://')
        assert json.loads(request(ports, 'GET', '/api/status')[0])['mode'] == 'AP'
    with reader('full') as ports:
        body, _ = request(ports, 'PUT', '/books/a.epub', b'contents', code=500)
        assert b'disk full' in body
        assert request(ports, 'GET', '/books/a.epub')[0] == b'original'
    with reader('oom') as ports:
        body, _ = request(ports, 'POST', '/api/crypto', b'{"op":"random"}',
                          {'Content-Type': 'application/json'}, code=503)
        assert json.loads(body) == {"error": "out of memory"}
    with reader("tls") as ports:
        body, _ = request(ports, "POST", "/api/fetch", b"{}",
                          {"Content-Type": "application/json"}, code=503)
        assert b'Memory error' in body
    print('Passed pages, settings, discovery, DAV, curl retry, WebSocket capacity, AP redirect, full card and OOM')


if __name__ == '__main__':
    checks()
