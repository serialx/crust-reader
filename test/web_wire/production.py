"""Drive real Rust endpoint bindings through the session's physical sockets."""

from pathlib import Path
import subprocess as sp
import json
import os
import re
import sys
from build import HERE, ROOT

WEB = ROOT / "src/network"
SERVER = (WEB / "WebPages.cpp").read_text()


def span(s, first, last):
    start = s.index(first)
    return s[start : s.index(last, start)]


def build(out, archive, *, loopback=None):
    host = archive.parents[3] if loopback is None else out
    stubs = HERE.parent / "web_server"
    target = out.resolve() / "production-target"
    sp.run(
        [
            "cargo",
            "build",
            "--release",
            "--locked",
            "--offline",
            "--target-dir",
            target,
            "-p",
            "xp-ffi",
            "--features",
            "web-session-test",
        ],
        cwd=ROOT / "rust",
        check=True,
        env={**os.environ, "RUSTFLAGS": "-C panic=abort", "RUSTC_BOOTSTRAP": "1"},
    )
    # The vendor surfaces are the same ones used by the parent oracle.
    # Never compile the parent dispatcher or bind it to the Rust socket.
    endpoints = (stubs / "Endpoints.h").read_text()
    endpoints = endpoints.replace(
        span(
            endpoints, "inline void WebServer::addHandler", "struct WifiPowerSaveGuard"
        ),
        "",
    )
    source = ['#include "Host.h"', '#include "MD5Builder.h"', endpoints]
    source.extend(
        '#include "src/network/' + h + '"'
        for h in re.findall(r'^#include "(html/[^"]+)"', SERVER, re.M)
    )
    source.append("#include <mutex>\n")
    source.append(SERVER[SERVER.index("struct WebPageBytes") :])
    (out / "Fixtures.inc").write_text("\n".join(source))
    sdk = (WEB / "WebPhysical.cpp").read_text()
    body = span(sdk, "namespace {", "}  // namespace")
    body += '} // namespace\nextern "C" {\n'
    for first, last in [
        ("uint32_t xp_web_ticks", "void xp_web_sha1"),
        ("const char* xp_web_hostname", "uint32_t xp_web_address"),
        ("uint32_t xp_web_radio_mode", "XpWebText xp_web_version"),
        ("XpWebText xp_web_version", "bool xp_web_forget_family"),
        ("bool xp_web_file_digest", "void* xp_web_tls_new"),
    ]:
        body += span(sdk, first, last)
    body += (ROOT / "test/net_diagnostics/legacy/web.inc").read_text()
    body += sdk[sdk.index("void* xp_web_tls_new") :]
    body = body.replace(
        "pluginhttp::requestStreamAwake(", "pluginhttp::requestStream("
    ).replace("*std::launder(reinterpret_cast<HalFile*>(slot))", "::file(slot)")
    hal = (ROOT / "lib/hal/WebStorage.cpp").read_text()
    body += span(hal, "bool xp_web_sd_exists", "// The SDK owns")
    if loopback is not None:
        body = body.replace("return new (std::nothrow) Tls;",
                            'return host::fail("tls") ? nullptr : new (std::nothrow) Tls;')
    (out / "Physical.inc").write_text(body)
    flags = [
        "c++",
        "-std=c++20",
        "-DXP_SD_FONT_CATALOG",
        "-DPLUGIN_CATALOG_STATUS_TEST",
        "-funsigned-char",
        "-UNDEBUG",
        "-O1",
        "-Wno-pragma-once-outside-header",
    ]
    paths = [
        stubs / "stubs",
        stubs,
        host / "generated/web",
        ROOT,
        host / "_deps/arduinojson-src/src" if loopback is None else loopback,
        ROOT / "rust/crates/xp-ffi/include",
        out,
    ]
    if loopback is not None:
        # Match the label in the current app with the host translation fixture.
        labels = {
            re.search(r"const STR_MEMORY_ERROR: u16 = (\d+)", header.read_text())[1]
            for header in (target / "release/build").glob("xp-core-*/out/i18n_generated.rs")
        }
        memory, = labels
        flags += ["-DXP_WEB_LOOPBACK", "-DXP_MEMORY_LABEL=" + memory]
    sp.run(
        flags
        + ["-I" + str(p) for p in paths]
        + [
            HERE / "Production.cpp",
            ROOT
            / "freeink-sdk/libs/font/FreeInkFont/third_party/freetype/src/base/md5.c",
            out / "digest.o",
            out / "sha.o",
            *([] if loopback is None else [out / "ports.o"]),
            HERE.parent / "cmake/xp_ffi_host.cpp",
            target / "release/libxp_ffi.a",
            "-o",
            out / "production",
        ],
        check=True,
    )


def text_events(encoded):
    return [bytes.fromhex(x) for x in encoded.split(";") if x]


def expected(events):
    status = None
    body = bytearray()
    headers = {}
    for e in events:
        if e.startswith((b"response:", b"response-bytes:", b"response-hex:")):
            assert status is None, "double reply on the parent"
            kind, code, mime, data = e.split(b":", 3)
            status = int(code)
            if kind == b"response":
                body.extend(data)
            elif kind == b"response-hex":
                body.extend(bytes.fromhex(data.decode()))
        elif e.startswith(b"chunk:"):
            body.extend(e[6:])
        elif e.startswith((b"static-chunk:", b"client-write:")):
            body.extend(bytes.fromhex(e.rsplit(b":", 1)[1].decode()))
        elif e.startswith(b"header:"):
            _, k, v = e.split(b":", 2)
            headers[k.lower()] = v
    return status, bytes(body), headers


def decoded(wire):
    head, body = wire.split(b"\r\n\r\n", 1)
    code = int(head.split()[1])
    headers = {}
    for line in head.split(b"\r\n")[1:]:
        k, v = line.split(b":", 1)
        headers[k.lower()] = v.strip()
    assert headers.get(b"connection", b"close").lower() == b"close"
    if headers.get(b"transfer-encoding") == b"chunked":
        chunks = bytearray()
        while True:
            size, body = body.split(b"\r\n", 1)
            n = int(size, 16)
            assert body[n : n + 2] == b"\r\n"
            chunks.extend(body[:n])
            body = body[n + 2 :]
            if not n:
                assert not body
                break
        body = bytes(chunks)
    return code, body, headers


def frames(wire):
    if not wire:
        return []
    head, data = wire.split(b"\r\n\r\n", 1)
    assert head.startswith(b"HTTP/1.1 101 ")
    messages = []
    while data:
        op, n = data[:2]
        data = data[2:]
        if n == 126:
            n = int.from_bytes(data[:2], "big")
            data = data[2:]
        assert n <= len(data)
        if op == 0x81:
            messages.append(data[:n])
        data = data[n:]
    return messages


def check(out):
    from run import http_cases, ws_cases, post, request, upload, frame
    from session import row

    def run(name, lines):
        return sp.check_output(
            [out / name], input="\n".join(lines) + "\n", text=True, timeout=90
        ).splitlines()

    inputs = []

    def add(group, h=b"", ws=b"", count=0, mode="H", split=2**32 - 1, quota=2**32 - 1):
        script = row(
            h,
            ws,
            count,
            split=split,
            quota=quota,
            action="P" if group == "progress" else mode,
            mode="C" if mode == "C" else "N",
        )
        inputs.append(
            (
                group,
                mode,
                " ".join(v or "-" for v in script.split(" ")),
                f"{mode} {split} {quota} 40 {count} {h.hex() or '-'} {ws.hex() or '-'}",
            )
        )

    for group, h, _ in http_cases():
        if group in {
            "registered",
            "conditional",
            "ap",
            "dav",
            "dav-raw",
            "multipart",
            "plain64",
        }:
            add(group, h, mode="A" if group == "ap" else "H")
    for path, params in [
        (b"/mkdir", b"name=new&path=%2F"),
        (b"/rename", b"path=%2Fbook.epub&name=b.epub"),
        (b"/move", b"path=%2Fbook.epub&dest=%2Ffolder"),
        (b"/delete", b"path=%2Fbook.epub"),
    ]:
        add("mutation", post(path, params))
    add("download", request(b"GET /download?path=%2Fbook.epub"))
    add("fallback", request(b"POST /not-found"))
    add("cancel", upload(payload=b"z" * 5000), mode="C")
    for group, w, _, count, _ in list(ws_cases())[:3]:
        add(group, ws=w, count=count, mode="W")
    base = next(ws_cases())[1].split(b"\r\n\r\n", 1)[0] + b"\r\n\r\n"
    add(
        "progress",
        ws=base
        + frame(1, b"START:test.epub:65537:/")
        + frame(2, b"x" * 8192) * 8
        + frame(2, b"z"),
        count=1,
        mode="W",
    )
    # Match the patched parent parser's event transcript against the old
    # application. The other side is fed only the bytes from the socket.
    native = run("native", [x[2] for x in inputs])
    parent = run(
        "application",
        [x[1] + r.split("|")[0] for x, r in zip(inputs, native, strict=True)],
    )
    current = run("production", [x[3] for x in inputs])
    for i, ((group, mode, _, _), before, after) in enumerate(
        zip(inputs, parent, current, strict=True)
    ):
        events, fs = before.split("|")
        h, w1, w2, w3, reply, files, trace = after.split("|")
        events = text_events(events)
        assert files == fs, (i, group, "file effect", len(files), len(fs))
        assert bytes.fromhex(reply) == b"crosspoint (on oracle);81"
        if mode == "C":
            assert not h and expected(events)[0] is None
            continue
        if mode == "W":
            for client, wire in enumerate([w1, w2]):
                prefix = f"ws:{client}:".encode()
                want = [e[len(prefix) :] for e in events if e.startswith(prefix)]
                got = frames(bytes.fromhex(wire))
                assert got == want, (i, group, client, got, want)
            assert not w3
        else:
            status, body, headers = expected(events)
            code, actual, fields = decoded(bytes.fromhex(h))
            if inputs[i][3].split()[5].startswith(b"GET /api/settings ".hex()):
                # The parent application has a small stand-in table here.
                # test/settings_table compares this answer for the real table.
                rows = json.loads(actual)
                assert len(rows) > 50 and all(r["key"] and r["name"] for r in rows)
                actual = body
            assert code == status and actual == body, (
                i,
                group,
                code,
                status,
                len(actual),
                len(body),
                actual[:45],
                body[:45],
            )
            for key in headers:
                assert headers[key] == fields.get(key), (i, group, key)
    print("Production session matched", len(inputs), "parent replies and file effects")

    # Incomplete input may not have a matching permissive response. The
    # transaction must still clean up without removing a completed file.
    def result(h, mode="H", split=2**32 - 1, quota=2**32 - 1):
        script = f"{mode} {split} {quota} 5 0 {h.hex()} -"
        wire, *_, files, trace = run("production", [script])[0].split("|")
        return bytes.fromhex(wire), files, text_events(trace)

    plugin = b"GET /plugin?name=p&file=main.js"
    tag = b'"900150983cd24fb0d6963f7d28e17f72"'
    code, body, fields = decoded(result(request(plugin), "P")[0])
    assert code == 200 and body == b"abc" and fields[b"etag"] == tag
    for value, status in [(tag, 304), (tag[1:-1], 200), (tag + b"X", 200)]:
        h = request(plugin, b"If-None-Match: " + value + b"\r\n")
        code, body, fields = decoded(result(h, "P")[0])
        assert code == status and fields[b"etag"] == tag
        assert body == (b"" if status == 304 else b"abc")

    # Stop after each job transition. The next session must start empty.
    jobs = b"/api/plugin-jobs"
    steps = [
        post(jobs, b'{"plugin":"p","action":"run"}', b"application/json"),
        request(b"GET " + jobs + b"/claim?plugin=p"),
        post(jobs + b"/complete", b'{"id":1,"claim":1,"ok":true}', b"application/json"),
        request(b"GET " + jobs + b"/status?id=1"),
    ]
    keys = [b'"id":1', b'"claim":1', b'"ok":true', b'"result":']
    for stop in range(1, len(steps) + 1):
        batch = ",".join(h.hex() for h in steps[:stop])
        line = run("production", [f"H 4294967295 4294967295 50 0 {batch} -"])[0]
        replies = bytes.fromhex(line.split("|")[0]).split(b"HTTP/1.1 ")[1:]
        assert len(replies) == stop
        for reply, key in zip(replies, keys):
            assert reply.startswith(b"200 ") and key in reply
    print("Plugin file tags and interrupted job phases matched")

    _, baseline, _ = result(request(b"GET /api/status"))
    half = upload(payload=b"z" * 6000)
    raw = post(b"/new", b"a" * 5000, b"text/plain", b"PUT")
    for h in [half, raw]:
        for split in (0, 1, len(h) // 2, len(h) - 71):
            wire, files, trace = result(h, "D", split)
            assert not wire and files == baseline
    first = upload(params=b'name="file"; filename="first.epub"')
    _, complete, _ = result(first)
    bad = upload(
        params=b'name="file"; filename="first.epub"',
        ending=b"\r\n" + upload(ending=b"X").split(b"--abc\r\n", 1)[1],
    )
    wire, files, trace = result(bad)
    assert files == complete and files != baseline
    assert any(b"ABORT" in e.upper() for e in trace)
    for q in [0, 7, 200]:
        wire, files, _ = result(request(b"GET /"), quota=q)
        assert len(wire) == q and files == baseline
    print(
        "Production session cleaned up disconnects, a bad later part and short writes"
    )


if __name__ == "__main__":
    out, archive = map(Path, sys.argv[1:])
    build(out, archive)
    check(out)
