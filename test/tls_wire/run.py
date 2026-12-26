"""Compare real reader calls with the baseline. Only --record writes observations."""

import argparse
import json
import tempfile
import time
from pathlib import Path

from server import context, exchange, reply

HERE = Path(__file__).resolve().parent
BASE = "https://reader.test"
FONTS = "https://github.com/crosspoint-reader/crosspoint-fonts/releases/download/sd-fonts-m1-b4/"
LCP = "https://lcp.freeink.org/"
CALLS = {
    "opds-basic": "/feed?q=test",
    "opds-bearer": "/publication",
    "opds-probe": "/feed",
    "form": "/token",
    "refresh": "/refresh",
    "implicit": "/authorize",
    "opds-indirect": "/acquisition",
    "opds-search": "/search.xml",
    "cover": "/cover.png",
    "index": "/plugin/lists",
    "details": "/plugin/item",
    "mint": "/plugin/token",
    "event-file": "/event/file",
    "ko-rich": "/",
    "sync-auth": "/api/v1/bookmarks/abcd?cursor=0&limit=1",
    "book": "/books/sample.epub",
    "opds-license": "/sample.lcpl",
    "enroll": LCP + "enroll",
    "unlock": LCP + "unlock",
    "fulfill": LCP + "fulfill",
    "ota-check": "https://api.github.com/repos/serialx/crust-reader/releases/latest",
    "ota-download": "https://github.com/serialx/crust-reader/releases/download/example/crust-example-x4.bin",
    "font-manifest": FONTS + "fonts.json",
    "font": FONTS + "sample.cpfont",
    "hub": "https://pluginhub.crosspointreader.com/manifest.json",
    "catalog": "/plugin/auth",
    "browse": "/plugin/books a",
    "event": "/plugin/event",
    "plugin-file": "/plugin/download",
    "relay": "/plugin/relay",
    "fetch": "/fetch",
    "fetch-post": "/fetch",
    "ko-auth": "/",
    "ko-get": "/",
    "ko-create": "/",
    "ko-update": "/",
    "sync-probe": "/api/v1/bookmarks/abcd?cursor=0&limit=1",
    "sync-get": "/api/v1/bookmarks/abcd?limit=10&cursor=0",
    "sync-put": "/api/v1/bookmarks/abcd",
    "sync-session": "/api/v1/stats/sessions",
    "clip-get": "/api/v1/clippings/abcd?cursor=0&limit=1&format=reader",
    "clip-put": "/api/v1/clippings/abcd",
}
DRIVERS = {
    "cover": "book",
    "ota-check": "ota",
    "ota-download": "ota",
    "font-manifest": "file",
    "hub": "file",
    "sync-probe": "sync-get",
}


def redirect(location):
    return reply(302, headers=b"Location: " + location + b"\r\n")


SHORT = (reply(body=b"ab", length=4),)
REST = reply(206, b"cd", b"Content-Range: bytes 2-3/4\r\n")
CHUNKED = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n1\r\no\r\n1\r\nk\r\n0\r\n\r\n"
COMMON = {
    "fixed": [reply()],
    "chunked": [CHUNKED],
    "redirect": [redirect(b"/second"), redirect(b"https://other.test/final"), reply()],
    "no-location": [reply(302)],
    "auth": [reply(401, headers=b'WWW-Authenticate: Basic realm="test"\r\n')],
    "unavailable": [reply(503)],
    "short": [SHORT, REST],
    "stall": ["stall"],
    "long-line": [reply(headers=b"X-Test: " + b"a" * 4096 + b"\r\n")],
}


def scripts():
    for name, path in CALLS.items():
        url = BASE + path if path.startswith("/") else path
        for scenario, steps in COMMON.items():
            yield name, scenario, DRIVERS.get(name, name), url, steps
    form = b'<form action="/login"><input name="email" type="email"><input name="pw" type="password"></form>'
    yield (
        "implicit",
        "cookies",
        "implicit",
        BASE + "/authorize",
        [
            reply(body=form, headers=b"Set-Cookie: sid=sample; Path=/\r\n"),
            redirect(b"opds://authorize/#access_token=test"),
        ],
    )
    yield "clip-put", "ack", "clip-put", BASE + "/api/v1/clippings/abcd", [reply(body=b'{"accepted":1}')]
    yield "mint", "token", "mint", BASE + "/plugin/token", [reply(body=b'{"token":"example"}')]
    yield "catalog", "reuse", "session", BASE + "/list", [reply(), reply()]
    yield "catalog", "stale", "session", BASE + "/list", [reply(), "drop", reply()]
    yield "catalog", "stale-post", "session-post", BASE + "/list", [reply(), "drop", reply()]
    for name in ("clip-put", "sync-put"):
        driver = name.replace("-put", "-pair")
        probe = reply(body=b'{"sync_version":1}')
        ack = reply(body=b'{"accepted":1}')
        yield name, "reuse", driver, BASE + CALLS[name], [probe, ack]
        yield name, "stale", driver, BASE + CALLS[name], [probe, "drop", ack]
    yield "fetch", "offset", "fetch-offset", BASE + "/fetch", [REST]
    yield "fetch", "rewind", "fetch-offset", BASE + "/fetch", [reply(body=b"full")]
    yield "book", "binary", "book", BASE + CALLS["book"], [reply(body=b"PK\x00\xff\r\n")]
    yield (
        "ko-get",
        "progress",
        "ko-get",
        BASE,
        [reply(body=b'{"document":"abcd","progress":"/body/p","percentage":0.5}')],
    )
    for name in ["book", "fetch", "ota-download"]:
        url = CALLS[name]
        if url.startswith("/"):
            url = BASE + url
        for case, steps in {
            "ignore-range": [SHORT, reply(body=b"full")],
            "bad-range": [SHORT, reply(206, b"cd", b"Content-Range: bytes 1-2/4\r\n")],
            "no-progress": [(reply(body=b"", length=1),)] * 3,
            "limit": [redirect(b"/loop")] * 6,
            "mixed": [reply(status, headers=b"Location: /hop\r\n") for status in (301, 303, 307, 308)]
            + [reply()],
        }.items():
            yield name, case, DRIVERS.get(name, name), url, steps
    for case, steps in {
        "reuse": [reply(), reply()],
        "stale": [reply(), "drop", reply()],
        "close": [(b"HTTP/1.1 200 OK\r\n\r\nok",)],
        "csp": [reply(headers=b"Content-Security-Policy: " + b"x" * 4200 + b"\r\n")],
        "header-budget": [reply(headers=(b"X: " + b"x" * 2800 + b"\r\n") * 3)],
        "count": [reply(headers=b"X: y\r\n" * 65)],
        "truncated-chunk": [(CHUNKED[:-7],)],
        "chunked-and-length": [CHUNKED.replace(b"Transfer-", b"Content-Length: 99\r\nTransfer-")],
        "no-content": [reply(204, b"", length=99)],
        "unsupported": [reply(headers=b"Transfer-Encoding: gzip\r\n")],
    }.items():
        yield (
            "sdk",
            case,
            "reuse" if case in ("reuse", "stale") else "sdk",
            "http://reader.test:8080/test",
            steps,
        )


def compare(path, data, record):
    if record:
        # One scenario per line keeps changes to a single response easy to review.
        lines = [f"  {json.dumps(key)}: {json.dumps(value)}" for key, value in data.items()]
        path.write_text("{\n" + ",\n".join(lines) + "\n}\n")
        return
    expected = json.loads(path.read_text())
    if data != expected:
        for key in dict.fromkeys([*expected, *data]):
            if data.get(key) != expected.get(key):
                raise AssertionError(
                    f"{path.name} {key}: expected {expected.get(key)!r}, got {data.get(key)!r}"
                )


def download_faults(probe, ctx):
    response = reply(headers=b"X-Test: a\r\nX-Test: b\r\n")
    wire = ("GET /file HTTP/1.1\r\nHost: reader.test\r\n"
            "User-Agent: CrossPoint-ESP32-wire\r\nConnection: keep-alive\r\n\r\n")
    for phase, code in (("start", 3), ("write", 3), ("header", 3), ("body", 3),
                        ("retry", 3), ("replace", 2), ("split", 0)):
        script = [SHORT if phase == "retry" else response]
        result, _ = exchange(probe, "fault-" + phase, "http://reader.test/file", script, ctx)
        expected = [] if phase == "start" else [[1, "plain", wire]]
        if result["requests"] != expected:
            raise AssertionError(phase + ": request mismatch")
        status, gaps = result["result"].split(" gaps=")
        if status != f"code={code} part=0" or result["body"] != ("old" if code else "ok"):
            raise AssertionError(phase + ": download or cleanup mismatch")
        if phase == "split" and int(gaps) < response.index(b"\r\n\r\n") + 3:
            raise AssertionError("missing header read boundaries")

    # Five redirects still leave twenty data attempts. A twenty-first
    # byte cannot be requested once that budget is exhausted.
    for total in (20, 21):
        steps = [redirect(b"/file")] * 5
        steps += [reply(206, b"x", f"Content-Range: bytes {i}-{i}/{total}\r\n".encode())
                  for i in range(20)]
        result, _ = exchange(probe, "fault-limit", "http://reader.test/file", steps, ctx)
        expected = [wire] * 6 + [wire[:-2] + f"Range: bytes={i}-\r\n\r\n" for i in range(1, 20)]
        if [request[2] for request in result["requests"]] != expected:
            raise AssertionError("retry budget or Range mismatch")
        code, body = (0, "x" * 20) if total == 20 else (1, "old")
        if result["result"] != f"code={code} part=0 gaps=0" or result["body"] != body:
            raise AssertionError("retry limit or replacement mismatch")


def http(args, folder):
    ctx = context(folder)
    download_faults(args.probe, ctx)
    captures = {}
    # Intern repeated requests. Latin-1 round trips all bytes, including CRLF.
    wires = []
    for name, scenario, kind, url, steps in scripts():
        key = f"{name}/{scenario}"
        try:
            result, _ = exchange(args.probe, kind, url, steps, ctx)
        except Exception as e:
            raise RuntimeError(key) from e
        if not result["requests"]:
            raise AssertionError(key + ": no request")
        for entry in result["requests"]:
            if entry[2] not in wires:
                wires.append(entry[2])
            entry[2] = wires.index(entry[2])
        captures[key] = result
    requests = {f"wire/{i}": value for i, value in enumerate(wires)}
    compare(args.goldens / "http.json", {**requests, **captures}, args.record)
    print(f"{len(CALLS)} caller profiles, {len(captures)} HTTP scenarios, {len(wires)} distinct requests")


def tls(args, folder):
    matrix = {}
    for kind in ["rsa", "ecdsa"]:
        for version in ["TLSv1_2", "TLSv1_3", "both"]:
            matrix[kind + "-" + version] = context(folder, version, kind=kind)
    matrix.update(
        expired=context(folder, expired=True),
        wrong_name=context(folder, name="wrong.test"),
        p256=context(folder, "TLSv1_3"),
        retry=context(folder, "TLSv1_2"),
        close=context(folder),
        small=context(folder, "TLSv1_3"),
        large=context(folder),
    )
    matrix["p256"].set_ecdh_curve("prime256v1")
    info, outcomes = {}, {}
    for name, ctx in matrix.items():
        payload = b"x" * 18000 if name in ("small", "large") else b"ok"
        result, observed = exchange(
            args.probe, "sdk", BASE + "/test", [reply(body=payload)], ctx, name, folder
        )
        info[name] = observed
        if not observed["hellos"]:
            raise AssertionError(name + ": no ClientHello")
        ok = bool(observed["sessions"])
        if not ok and "complete=1" in result["result"]:
            raise AssertionError(name + ": reported success without a session")
        if ok and (
            result["body"].encode("latin1") != payload or "status=200 complete=1" not in result["result"]
        ):
            raise AssertionError(name + ": incomplete response")
        if name == "small":
            ok = ok and observed["hellos"][0]["mfl"] == "03" and 0 < observed["max_encrypted_record"] <= 2080
        if name == "large":
            ok = ok and observed["max_encrypted_record"] >= 16384
        outcomes[name] = ok
    if args.record or args.info:
        compare(args.info or args.goldens / "hello.json", info, True)
    compare(args.goldens / "tls.json", outcomes, args.record)
    print(f"{len(matrix)} TLS servers, {sum(outcomes.values())} successful")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("probe", type=Path)
    parser.add_argument("suite", choices=["http", "tls", "crypto", "all"], default="all", nargs="?")
    parser.add_argument("--goldens", type=Path, default=HERE)
    parser.add_argument("--record", action="store_true")
    parser.add_argument("--info", type=Path)
    args = parser.parse_args()
    args.probe = args.probe.resolve()
    for suite in ("tls", "http", "crypto"):
        if args.suite not in (suite, "all"):
            continue
        start = time.monotonic()
        with tempfile.TemporaryDirectory() as tmp:
            if suite == "crypto":
                from vectors import crypto

                crypto(args, Path(tmp))
            else:
                {"http": http, "tls": tls}[suite](args, Path(tmp))
        print(f"{suite} took {time.monotonic() - start:.2f}s")
