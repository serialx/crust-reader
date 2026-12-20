"""Differential session transcripts, using the W1 fixtures and both shipping pumps."""

from collections import Counter
from pathlib import Path
import subprocess as sp
import sys
from build import ROOT, HERE, build, session
from run import http_cases, ws_cases, post, request, upload, frame

MAX = 2**32 - 1


def row(data=b"", ws=b"", count=0, split=MAX, pause=0, quota=MAX, mode="N", action="H"):
    return f"{action} {split} {quota} {pause} {mode} {count} {data.hex()} {ws.hex()}"


def cases():
    for group, data, each in http_cases():
        for i in range(1 if each else len(data), len(data) + 1):
            yield group, row(data, split=i, action="A" if group == "ap" else "H")
    for group, data, each, count, idle in ws_cases():
        for i in range(1 if each else len(data), len(data) + 1):
            yield (
                "ws-" + group,
                row(
                    ws=data,
                    count=count,
                    split=i,
                    action={0: "W", 120000: "I", 120001: "J"}[idle],
                ),
            )
    yield "cancel", row(upload(), action="C", mode="C")
    yield "valid-form", row(post(b"/move?path=%2Fa", b"to=b+c&n=0"))
    yield (
        "valid-json",
        row(post(b"/api/settings", b'{"toggle":true}', b"application/json")),
    )
    for quota in (0, 10, 200):
        yield "write-N", row(request(b"GET /download"), quota=quota)
    body = post(b"/move", b"x=y")
    for ms in (10, 4999, 5001):
        yield "read-" + str(ms), row(body, split=len(body) - 3, pause=ms)
    get = request(b"GET /api/status")
    for pause in (1, 50, 4999, 5000, 5001, 5002, 6000):
        yield "accept", row(get, split=0, pause=pause)
    for data in (
        get,
        post(b"/move", b"a=b"),
        post(b"/x", b"abc", b"text/plain", b"PUT"),
        upload(),
    ):
        for i in range(1, len(data)):
            for ms in (1, 4999, 5000, 5001, 60000):
                yield "read-" + str(ms), row(data, split=i, pause=ms)
            yield "disconnect", row(data, split=i, mode="D")
    for data in (get, request(b"GET /download"), request(b"GET /api/files")):
        for mode in "SBEN":
            for quota in range(300):
                yield "write-" + mode, row(data, mode=mode, quota=quota)
    fast = next(ws_cases())[1]
    for i in range(1, len(fast)):
        for ms in (10, 5000, 5001, 60000):
            yield "ws-read-" + str(ms), row(ws=fast, count=1, split=i, pause=ms)
        yield "ws-disconnect", row(ws=fast, count=1, split=i, mode="D")
    for mode in "SBEN":
        for quota in range(230):
            yield "ws-write-" + mode, row(ws=fast, count=1, mode=mode, quota=quota)
    for action in "WTRU":
        for count in (2, 3):
            yield (
                "interleave-" + action,
                row(get, fast[:-9] if action in "TU" else fast, count, action=action),
            )


def run(out):
    def execute(binary, lines):
        return sp.check_output(
            [out / binary], input="\n".join(lines) + "\n", text=True, timeout=100
        ).splitlines()

    rows = list(cases())
    # Native input uses a one-character placeholder for an empty hex field.
    native = execute(
        "native", [" ".join(x or "-" for x in r.split(" ")) for _, r in rows]
    )
    assert len(native) == len(rows)
    expected = []
    script = []
    for (group, r), result in zip(rows, native):
        value, commands = result.rsplit("|", 1)
        expected.append(value)
        script.append(r + " " + commands)
    actual = execute("session", script)
    assert len(actual) == len(rows)
    counts = Counter()
    safe = Counter()
    replay = {}
    aborts = set()
    for (group, r), a, b in zip(rows, expected, actual):
        try:
            kind = check(group, r, a, b)
        except AssertionError:
            print(group, r[:45], a[:115], b[:115])
            raise
        if kind == "safe":
            safe[group] += 1
            calls = b.split("|")[0]
            if "U3:" in calls or "R3:" in calls:
                aborts.add("H" + calls)
        else:
            counts[group] += 1
            if kind == "match":
                left, right = a.split("|")[0], b.split("|")[0]
                if left:
                    replay[r[0] + left] = r[0] + right
    print(
        "checked",
        sum(counts.values()),
        dict(counts),
        "safe",
        sum(safe.values()),
        dict(safe),
    )
    left = execute("application", list(replay))
    right = execute("application", list(replay.values()))
    assert len(left) == len(right) == len(replay)
    for case, a, b in zip(replay, left, right):
        assert a == b, case[:55]
    baseline, *cleanup = execute("application", ["H", *sorted(aborts)])
    assert cleanup and all(v.split("|")[1] == baseline.split("|")[1] for v in cleanup)
    for k, v in zip(replay, left):
        if k[0] == "C":
            assert v.split("|")[1] == baseline.split("|")[1]
    print("application transcripts", len(left), "aborted transactions", len(cleanup))


def response(data):
    if not data:
        return None
    head, body = bytes.fromhex(data).split(b"\r\n\r\n", 1)
    return int(head.split()[1]), body


def check(group, row, native, actual):
    action, split, quota, pause, mode, count, data, ws = row.split(" ")
    data = bytes.fromhex(data)
    ws = bytes.fromhex(ws)
    a, ta, da, ha, *wa = native.split("|")
    b, tb, db, hb, *wb = actual.split("|")
    assert da == db
    tick = int(tb.split(":")[0])
    if not int(count):
        assert tb.endswith("0-" + str(len(hb) // 2) + ",")
    if group in (
        "form",
        "pending-limit",
        "json",
        "chunked-request",
        "dav-abort",
        "upload-abort",
        "oversize",
    ) or (group == "malformed" and not data.startswith(b"POST /not-found")):
        if group == "chunked-request":
            head, body = bytes.fromhex(hb).split(b"\r\n\r\n", 1)
            assert head.startswith(b"HTTP/1.1 411 Length Required\r\n") and not body
        else:
            assert not hb or response(hb)[0] == 400
        assert not any(s.startswith(("A", "D", "F", "redirect")) for s in b.split(";"))
        if "U0:" in b:
            assert "U3:" in b and "U2:" not in b
        if "R0:" in b:
            assert "R3:" in b and "R2:" not in b
        return "safe"
    if group in ("read-5001", "read-60000", "disconnect") or (
        group == "read-5000" and not b
    ):
        assert tick == (0 if mode == "D" else 5000)
        assert not any(s.startswith(("A", "D", "F", "redirect")) for s in b.split(";"))
        if "U0:" in b:
            assert "U3:" in b
        if "R0:" in b:
            assert "R3:" in b
        return "deadline"
    if group.startswith("write-"):
        assert (a, ha) == (b, hb)
        if mode == "N":
            assert tick == (
                10000 if len(hb) // 2 == int(quota) and int(ta.split(":")[0]) else 0
            )
        else:
            assert ta == tb
        return "write"
    if group == "query":
        # A valid no-space Depth field is visible to the new parser.
        fields = b.split(";")[0].split(":")
        assert fields[7] == "31"
        fields[7] = ""
        assert ":".join(fields) == a.split(";")[0]
        assert a.split(";")[1:] == b.split(";")[1:]
        a = b
    if group == "pipeline" and data.startswith(b"POST"):
        assert b.endswith("706c61696e=616263;APostSettings;")
        assert a.split("706c61696e=")[0] == b.split("706c61696e=")[0]
        a = b
    if int(count):
        if group == "ws-disconnect" or (
            group.startswith("ws-write-") and mode in "EN" and int(quota) < 206
        ):
            assert b.endswith("0:1:;") and wb[0] == wa[0]
            if mode == "N":
                assert any(
                    int(x.split(":")[0]) in (10006, 10008)
                    for x in tb.split(",")
                    if ":" in x
                )
            return "disconnect"
        if group in ("ws-read-5001", "ws-read-60000") and ta != tb:
            assert b.endswith("0:1:;") and "0:2:" not in b
            return "deadline"
        hello = next(ws_cases())[1].split(b"\r\n\r\n")[0] + b"\r\n\r\n"
        if (
            (group == "ws-idle" and len(ws) < len(hello))
            or (group == "ws-handshake" and "0:2:" not in a)
            or (group == "ws-length" and len(ws) > len(hello) + 15360 + 8)
            or (
                group == "ws-frames"
                and ws[len(hello) :]
                not in (
                    frame(8, b""),
                    frame(9, b"ping") + frame(10, b"pong"),
                    frame(1, b"a", fin=False)
                    + frame(0, b"b", fin=False)
                    + frame(0, b"c"),
                )
            )
        ):
            assert b in ("0:1:;", "0:2:2f75706c6f6164;0:1:;")
            assert tb.endswith("0-" + str(len(wb[0]) // 2) + ",")
            return "safe"
        if group == "ws-handshake":
            # Select only a subprotocol the client actually offered.
            assert response(wa[0]) == response(wb[0])
            assert b"Sec-WebSocket-Protocol: arduino" not in bytes.fromhex(wb[0])
        else:
            assert (ta, wa) == (tb, wb)
    assert a == b
    assert response(ha) == response(hb)
    if group == "accept":
        assert ta == tb
    if group.startswith("read-"):
        assert int(pause) <= tick <= int(pause) + 1
    return "match"


def check_relay(out):
    # A short client write in block two and an abort after block one
    # must stop the upstream push and omit the chunk terminator.
    native, rust = [], []
    for chunked in (0, 1):
        for size, quota, abort in (
            (0, 100000, 0),
            (19, 100000, 0),
            (16387, 100000, 0),
            (16387, 5000, 0),
            (16387, 100000, 4096),
        ):
            native.append(f"{2 + chunked} {size} {quota} {abort} 00\n")
            rust.append(f"L{chunked} {size} {quota} {abort or 100000}\n")

    def run(name, cases):
        return sp.check_output([out / name], input="".join(cases).encode()).splitlines()

    expected = run("http", native)
    actual = run("application", rust)
    assert len(expected) == len(actual) == 10
    for case, before, after in zip(native, expected, actual):
        assert before and before == after, (case, before[:640], after[:640])
    print("Relay: 10 parent wire replies matched")


if __name__ == "__main__":
    from build import application

    out, packages, archive = (Path(p).resolve() for p in sys.argv[1:])
    build(out, packages, archive)
    session(out, packages, archive)
    application(out, archive)
    check_relay(out)
    rust = ROOT / "rust"
    target = out.resolve() / "cargo"
    sp.run(
        [
            "cargo",
            "build",
            "--locked",
            "-p",
            "xp-core",
            "--features",
            "web-wire",
            "--target-dir",
            target,
        ],
        cwd=rust,
        check=True,
    )
    sp.run(
        [
            "rustc",
            "-L",
            f"dependency={target}/debug/deps",
            "--extern",
            f"xp_core={target}/debug/libxp_core.rlib",
            "--edition=2021",
            "--cfg",
            "session",
            HERE / "driver.rs",
            "-o",
            out / "session",
            "-C",
            f"link-arg={out}/digest.o",
            "-C",
            f"link-arg={out}/sha.o",
        ],
        cwd=rust,
        check=True,
    )
    run(out)

    import production

    production.build(out, archive)
    production.check(out)
