"""Run with the pinned packages, a completed default build and xp_ffi_host_build."""

import argparse
from collections import Counter
from pathlib import Path
import subprocess as sp
from build import build, HERE, ROUTES, ROOT
import re


def request(line, headers=b"", body=b""):
    return line + b" HTTP/1.1\r\n" + headers + b"\r\n" + body


def post(
    path, data, mime=b"application/x-www-form-urlencoded", method=b"POST", size=None
):
    n = len(data) if size is None else size
    return request(
        method + b" " + path,
        b"Content-Type: " + mime + b"\r\nContent-Length: %d\r\n" % n,
        data,
    )


def upload(
    path=b"/upload",
    payload=b"a\x00b",
    ending=b"--\r\n",
    params=b'name="file"; filename="blob"',
    prefix=b"",
    size=None,
):
    data = (
        prefix
        + b"--abc\r\nContent-Disposition: form-data; "
        + params
        + b"\r\nContent-Type: application/octet-stream\r\n\r\n"
        + payload
        + b"\r\n--abc"
        + ending
    )
    return post(
        path + b"?path=%2F&filename=test.epub",
        data,
        b'multipart/form-data; boundary="abc"',
        size=size,
    )


def http_cases():
    for method in (b"GET", b"HEAD", b"POST"):
        for host in (
            b"foreign.example:80",
            b"crosspoint.LOCAL",
            b"192.168.4.1",
            b"[::1]",
            b"",
        ):
            yield (
                "ap",
                request(method + b" /api/status", b"Host: " + host + b"\r\n"),
                False,
            )
    yield (
        "plain64",
        post(b"/api/crypto", b'{"data":"' + b"x" * 65536 + b'"}', b"application/json"),
        False,
    )
    # These ceilings outside the checked endpoint are proposals. Keep both
    # outcomes visible so that changing either one fails the experiment.
    for data in (
        request(b"GET /api/status?" + b"x" * 8192),
        request(b"GET /api/status", b"Host: " + b"x" * 8193 + b"\r\n"),
        request(b"GET /api/status?" + b"x=y&" * 65),
        post(b"/move", b"x=" + b"x" * 32767),
        post(b"/api/settings", b"x" * 73729, b"text/plain"),
        post(b"/api/settings", b"x" * 35000, b"text/plain", size=33000),
        request(
            b"GET /api/status",
            b"Host: " + b"x" * 6000 + b"\r\nIf: " + b"y" * 3000 + b"\r\n",
        ),
    ):
        yield "pending-limit", data, False
    for path, method, _, _ in ROUTES:
        yield "registered", request(f"{method} {path}".encode()), False
    for (
        verb
    ) in "OPTIONS PROPFIND GET HEAD PUT DELETE MKCOL MOVE COPY LOCK UNLOCK".split():
        for path in ["/book.epub", "/folder", "/not%20found", "/.hidden"]:
            yield (
                "dav",
                request(
                    f"{verb} {path}".encode(),
                    b"Depth: 0\r\nDestination: https://host/new.epub\r\nOverwrite: F\r\nIf: x\r\nLock-Token: abc\r\nTimeout: 30\r\n",
                ),
                False,
            )
    # The frozen DAV handler ignores Range, even past the three-byte file.
    for edge in (b"0-0", b"2-2", b"0-2", b"3-", b"-1", b"2-1"):
        headers = b"Range: bytes=" + edge + b"\r\n"
        yield "dav", request(b"GET /book.epub", headers), False
    for data in [b"", b"a", b"z" * 1436, b"x" * 3000]:
        yield "dav-raw", post(b"/new?q=1", data, b"text/plain", b"PUT"), len(data) == 1
        yield (
            "dav-abort",
            post(b"/new", data, b"text/plain", b"PUT", len(data) + 2),
            False,
        )
    tag = re.search(
        rb'ETag = "\\"(.*?)\\""',
        (ROOT / "src/network/html/HomePageHtml.generated.h").read_bytes(),
    )[1]
    yield "conditional", request(b"GET /", b'If-None-Match: "' + tag + b'"\r\n'), False
    yield (
        "query",
        request(
            b"GET /api/files?empty=&k=A%2BB+C&flag&k=2&=v", b"Host: h\r\nDepth:1\r\n"
        ),
        True,
    )
    yield (
        "form",
        post(b"/move?path=%2Fa", b"to=b+c&flag&bad=%4Z&truncated=%2&n=0"),
        True,
    )
    yield "json", post(b"/api/settings", b'{"a":1}\x00rest', b"application/json"), False
    yield (
        "expect",
        request(
            b"PUT /book.epub", b"Expect: 100-continue\r\nContent-Length: 3\r\n", b"abc"
        ),
        False,
    )
    yield (
        "range",
        request(b"GET /download", b"Range: bytes=2-4\r\nConnection: keep-alive\r\n"),
        True,
    )
    yield "pipeline", request(b"GET /api/status") + request(b"GET /"), True
    yield (
        "pipeline",
        post(b"/api/settings", b"abc", b"text/plain") + request(b"GET /"),
        True,
    )
    yield "http10", b"GET /api/files HTTP/1.0\r\n\r\n", False
    for method in (b"POST /api/settings", b"PUT /book.epub"):
        yield (
            "chunked-request",
            request(
                method, b"Transfer-Encoding: chunked\r\n", b"3\r\nabc\r\n0\r\n\r\n"
            ),
            False,
        )
    for s in [
        b"bad\r\n",
        b"UNKNOWN / HTTP/1.1\r\n\r\n",
        b"GET /api/status\r\n",
        request(b"GET /api/status", b"NoColon\r\n"),
        request(b"GET /download", b"Host: one\r\nhost: two\r\n"),
        post(b"/move", b"ab", size=9),
        request(b"POST /not-found"),
    ]:
        yield "malformed", s, False
    for p in [b"/upload", b"/api/fonts/upload", b"/api/plugin-fs"]:
        yield "multipart", upload(p), True
        yield (
            "multipart-shadow",
            upload(
                p,
                prefix=b'--abc\r\nContent-Disposition: form-data; name="filename"\r\n\r\nshadow.epub\r\n',
            ),
            False,
        )
        yield (
            "multipart",
            upload(
                p,
                prefix=b'--abc\r\nContent-Disposition: form-data; name="meta"\r\n\r\nv\r\nw\r\n',
            ),
            False,
        )
        for n in [0, 1435, 1436, 1437, 4096]:
            yield "multipart", upload(p, b"d" * n + b"\r\n--abX"), False
    yield "multipart", upload(ending=b"--"), False
    yield "multipart", upload(params=b'filename="a"; name="f"'), False
    yield (
        "multipart",
        upload(ending=b"\r\n" + upload().split(b"--abc\r\n", 1)[1]),
        False,
    )
    for data in [
        upload(ending=b"-"),
        upload(ending=b"X"),
        upload(size=112),
        upload(params=b'name="x"; name="duplicate"'),
        upload(payload=b"xyz" * 700)[:-10],
        upload()[:-7],
    ]:
        yield "upload-abort", data, len(data) < 400
    for n in (8192, 8193, 16384):
        yield "oversize", request(b"POST /upload?" + b"a" * n), False
        yield "oversize", request(b"POST /upload", b"X: " + b"b" * n + b"\r\n"), False
    yield "oversize", upload().replace(b"path=", b"a=1&" * 32 + b"path="), False


def frame(op, data, mask=True, fin=True, wide=False):
    head = bytes([op + 128 * fin])
    n = len(data)
    if wide:
        head += bytes([127 + 128 * mask]) + n.to_bytes(8, "big")
    elif n >= 126:
        head += bytes([126 + 128 * mask]) + n.to_bytes(2, "big")
    else:
        head += bytes([n + 128 * mask])
    if mask:
        key = b"abcd"
        head += key
        data = bytes(x ^ key[i % 4] for i, x in enumerate(data))
    return head + data


def ws_cases():
    h = request(
        b"GET /upload",
        b"Connection: keep-alive, Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n",
    )
    fast = h + frame(1, b"START:test.epub:3:/") + frame(2, b"abc")
    yield "fast", fast, True, 1, 0
    for n in [2, 3]:
        yield "concurrent", fast, False, n, 0
    for timeout in (120000, 120001):
        yield "idle", h, False, 1, timeout
        yield "idle", h[:15], False, 1, timeout
    for data in (
        h,
        h.replace(b"13", b"12"),
        h.replace(b"Upgrade:", b"Other:"),
        h[:-2] + b"Sec-WebSocket-Protocol: x\r\n\r\n",
        request(b"GET /"),
    ):
        yield "handshake", data, False, 1, 0
    for n in (0, 1, 125, 126, 127, 4096, 15360, 15361):
        yield "length", h + frame(2, b"x" * n), False, 1, 0
    for f in [
        frame(1, b"hello", False),
        frame(2, b"abc", wide=True),
        frame(8, b""),
        frame(9, b"ping") + frame(10, b"pong"),
        frame(3, b"!"),
        frame(1, b"a", fin=False) + frame(0, b"b", fin=False) + frame(0, b"c"),
        b"\x82",
        b"\x82\x7f" + b"\xff" * 8,
        frame(2, b"abc")[:-2],
    ]:
        yield "frames", h + f, False, 1, 0


def compare(out, mode, cases):
    counts = Counter()
    pending = []
    for group, wire, each, *args in cases:
        for split in range(1 if each else len(wire), len(wire) + 1):
            if mode == "H":
                quota, pause = args[:2] or (2**32 - 1, 0)
                if len(args) > 2:
                    split = args[2]
                prefix = f"{int(group == 'ap')} {split} {quota} {pause}"
            else:
                clients, idle = args
                prefix = f"{clients} {split} {idle}"
            pending.append((group, f"{prefix} {wire.hex()}"))

    def execute(name, rows):
        return sp.check_output(
            [out / name], input="\n".join(rows) + "\n", text=True, timeout=60
        ).splitlines()

    results = execute("http" if mode == "H" else "ws", [row for _, row in pending])
    assert len(results) == len(pending)
    inputs = []
    expected = []
    for (_, row), response in zip(pending, results):
        if mode == "H":
            response, commands = response.rsplit("|", 1)
            row += " " + commands
        inputs.append(mode + " " + row)
        expected.append(response)
    actual = execute("driver", inputs)
    assert len(actual) == len(expected)
    for (group, row), a, b in zip(pending, expected, actual):
        if group == "pending-limit":
            assert ";A" in a and "|048545450" in a and b == "|0", (
                group,
                a[:60],
                b[:60],
            )
            counts[group] += 1
            continue
        if a != b:
            i = next(
                (i for i, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b))
            )
            raise AssertionError(
                (
                    group,
                    row[:130],
                    i,
                    a[max(0, i - 35) : i + 75],
                    b[max(0, i - 35) : i + 75],
                )
            )
        counts[group] += 1
    exceptions = counts.pop("pending-limit", 0)
    print(
        mode,
        sum(counts.values()),
        dict(counts),
        "pending policy differences",
        exceptions,
    )


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("out", type=Path)
    p.add_argument("packages", type=Path)
    p.add_argument("archive", type=Path)
    a = p.parse_args()
    build(a.out, a.packages, a.archive)
    sp.run(
        [
            "rustc",
            "--edition=2021",
            HERE / "driver.rs",
            "-o",
            a.out / "driver",
            "-C",
            f"link-arg={a.out}/digest.o",
            "-C",
            f"link-arg={a.out}/sha.o",
        ],
        check=True,
    )
    cases = list(http_cases())
    cases += [
        ("stalled-write", request(b"GET /download"), False, n, 0) for n in [0, 10, 200]
    ]
    cases += [
        (
            "delayed-body",
            post(b"/move", b"x=y"),
            False,
            2**32 - 1,
            ms,
            len(post(b"/move", b"x=y")) - 3,
        )
        for ms in [10, 4999, 5001]
    ]
    cases += [
        ("accept", request(b"GET /api/status"), False, 5000, ms, 0) for ms in [50, 6000]
    ]
    compare(a.out, "H", cases)
    compare(a.out, "W", ws_cases())

    from build import session, application
    import production

    session(a.out, a.packages, a.archive)
    application(a.out, a.archive)
    production.build(a.out, a.archive)
    production.check(a.out)
