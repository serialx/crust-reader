"""Run from the checkout. Only case names, counts and peak bytes go to logs."""
from pathlib import Path
import json
import struct
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
START = "https://a.test/login/start"
ID = '<form action="next"><input type=email name=mail></form>'
PASSWORD = '<form><input name=user><input type=password name=p></form>'
CALLBACK = "opds://authorize/#access_token=demo%2B%26+%Q0%00&extra=x"


def redirect(location, *cookies, status=302):
    return status, "", [("location", location)] + [("set-cookie", c) for c in cookies]


def page(html, *cookies):
    return 200, html, [("set-cookie", c) for c in cookies]


def cases():
    basic = '{"type":"http://opds-spec.org/auth/basic"}'
    link = '{"rel":["refresh","authenticate"],"href":"first"}'
    flow = '{"links":[' + link + ',{"href":"/r","rel":"refresh"}],"type":"auth/oauth/password"}'
    implicit = '{"type":"auth/oauth/implicit","links":[{"href":"/login","rel":"authenticate"}]}'
    for i, obj in enumerate([
        basic, flow, implicit, ",".join((basic, flow, implicit)), '{}', '"bad"', '',
        '{"type":"auth/oauth/password"},{"type":"auth/oauth/implicit"}',
        '{"type":"auth/basic auth/oauth/implicit auth/oauth/password","links":[' + link + ',' + link + ']}',
        '{"nested":{"type":"auth/basic"},"links":[]}',
        flow + ',' + flow.replace("first", "second"),
        flow.replace('first', r'a\uD834\uDD1E\u0000\t\/\q'),
        flow.replace('first', r'\uD800\uD800a\uDEAD'),
        flow.replace('first', r'\uXX00'), flow.replace("first", ""),
        flow.replace('"refresh","authenticate"', '"other"'),
        flow.replace('first', 'a' * 767 + 'é'), flow.replace('first', 'a' * 2047),
        flow.replace('first', 'a' * 2048), flow.replace('first', 'z' * 9000),
        basic + ',{"x":truX}', basic + ',' + '[' * 32,
        '{"type":"auth/basic\\u0000auth/oauth/password"}',
        '{"type":"auth/oauth/password","links":[{"href":"","rel":"authenticate"},' + link + ']}',
    ]):
        yield f"doc-{i}", "doc", '{"authentication":[' + obj + ']}', []
    for i, doc in enumerate(['', '{}', '[{"authentication":[' + basic + ']}]', '{"authentication":[' + basic,
                             '{"authentication":[' + flow[:-1], '{"authentication":true}', '{"x":null,"a":-3.2e+2}',
                             '{"authentication":[' + basic + '],"x":"\\uaz"}']):
        yield f"broken-{i}", "doc", doc, []
    for i, value in enumerate(['""', '"abc"', 'true', 'null', '["abc"]', '{"nested":"no"}', '1',
                               '"abc","access_token":"def"', '"ok","x":faux', '"\\uD83D\\uDC40"',
                               '"\\uD800\\n"', '"\\u0x"', '"a' + 'b' * 2047 + '"', '"broken']):
        yield f"field-{i}", "field", '{"a":{"access_token":"ignore"},"access_token":' + value + '}', []
    for n in [0, 1, 767, 768, 769, 2046, 2047, 2048, 2049, 8192]:
        yield f"href-{n}", "doc", '{"authentication":[' + flow.replace('first', 'z' * n) + ']}', []
        yield f"key-{n}", "field", '{"' + 'x' * n + '":1,"access_token":"test"}', []
    for i in range(1, len(flow) + 1):
        yield f"cut-{i}", "doc", '{"authentication":[' + flow[:i], []
    for i, form in enumerate([
        '<form><input name\x0b=\x0buser>', '<form><input name=login>', '<form><input name=email>',
        '<form><input id=account name=x type=text>', '<form><input type=checkbox checked name=x><input name=user>',
        '', '<formation><input name=user>', '<form', '<form><input name=q>', ID, PASSWORD, ID + PASSWORD,
        ID + ID.replace("next", "last"), '<FORM ACTION = "/?x=&amp;y"><INPUT TYPE=PaSSword NAME=a/>',
        '<form><input name=q><input type=email name=b>', '<form><input id=signIn name=q>',
        '<form><input name=q autocomplete=username>', '<form><input name=account>',
        '<form><input name=IDENT><input type=button name=no><input type=password>',
        '<form><input type=hidden name="a&amp;b" value="&quot;&#39;&lt;&gt;&amp;&#10;">'
        '<input name=z type=checkbox checked><input name=y type=radio checked=false value=yes>'
        '<input type=checkbox name=x unchecked><input type=radio name=j checkedness>'
        '<input name=h type=hidden><input name=ignore type=submit><input name=user>'
        '<input name=p type=password><input name=p type=password>',
        "<form action='abc><input name='user>", '<form><input name=user',
        '<form><input type=email data-name=x name=real>', '<form><input name=user\x0btype=text>',
        '<form ' + ' ' * 2042 + '><input name=user>', '<form ' + ' ' * 2041 + '><input name=user>',
        '<form><input name=user ' + 'x' * 2050 + '>', '<form><input name=user><input ' + ' ' * 2100,
        '<form>' + '<input name=a type=hidden value="é">' * 400 + '<input name=user>',
        '<form><input name=user type=><input name=z type=reset>',
    ]):
        yield f"form-{i}", "form", form, []
    done = redirect(CALLBACK)
    same = [page(PASSWORD), done]
    chain = [redirect("//sso.test/welcome", "id=one; Domain=.a.test", "empty="),
             page(ID, "s=one; DOMAIN= .test ; Path=/", "other=two"),
             page(PASSWORD, "s=new; Domain=test"), redirect("https://a.test/finish"), done]
    for name, replies in [
        ("same", same), ("federated", chain),
        ("foreign-action", [page(PASSWORD.replace("<form>", "<form action='https://b.test/check'>")), done]),
        ("downgrade", [redirect("http://b.test/entry"), page(PASSWORD), done]),
        ("rejected", [page(PASSWORD), page(PASSWORD)]),
        ("bad-action", [page(ID.replace("next", "ftp://bad"))]),
        ("bad-redirect", [redirect("https://a.test:65536/")]),
        ("missing-location", [(304, "", [])]), ("callback-empty", [redirect("opds://x?access_token=&access_token=b")]),
        ("callback-query", [redirect("opds://x?notaccess_token=x&access_token=%41%2f+%")]),
        ("callback-missing", [redirect("opds://x#other=1")]),
        ("loop", [redirect("/again")] * 10), ("ten", [page(ID)] * 9 + [done]),
        ("no-form", [page("<html>")]), ("page-cut", [page("a" * 16380 + PASSWORD)]),
        ("page-full", [page(PASSWORD + "a" * 20000), done]),
        ("cookies", [redirect("/x", "bad", "=none", "  =x", "  sid =a=b; Domain=.", "sid=x", "sid=y"),
                     redirect("//sub.a.test/y", "other=two; Domain=a.test"), redirect("//nota.test/x"), done]),
        ("relative", [redirect("go?next=https://x/y", status=399), page(ID), redirect("../a", status=307), done]),
        ("locations", [(301, "", [("location", "/one"), ("location", "/two")]), done]),
        ("large-cookie", [redirect("/x", "k=" + "x" * 4000), done]),
    ]:
        yield name, "flow", START, replies
    for i, url in enumerate(["bad", "ftp://x", "https://:80/", "https://a.test:0/", "https://x:/",
                             "HTTPS://u@a.test:00443/a/b?redirect_uri=old&client_id=c&response_type=x",
                             "http://a.test:8080/a?otherclient_id=1&client_id=two", "https://a.test"]):
        yield f"url-{i}", "flow", url, [page(ID), done]
    for name, url, replies in [
        ("identity", START, [page(ID), page(PASSWORD), done]),
        ("sso-entry", "https://login.test/start", same),
        ("port", "HTTP://a.test:00081?next=https://z/z", [redirect("finish"), done]),
        ("callback-prefix", START, [redirect("opds://x?preaccess_token=t#access_token=a#b")]),
        ("callback-case", START, [redirect("OPDS://x?access_token=a")]),
        ("cookie-domain", START, [redirect("//sub.a.test/", "a=; Domain=.a.test", "a=2;domain=TEST",
                                         "b=x;domain=wrong.test", "a=3; domain=a.test"), done]),
        ("long-body", START, [page("<form>" + "<input type=password name=p>" * 540), done]),
        ("exact-page", START, [page(" " * (16384 - len(PASSWORD)) + PASSWORD), done]),
        ("identifier-after-password", START, [page(PASSWORD), page(ID), done]),
        ("late-denial", START, [page(PASSWORD), redirect("/again"), page(PASSWORD)]),
        ("post-redirect", START, [page(PASSWORD), redirect("/r", status=308), done]),
    ]:
        yield name, "flow", url, replies
    for step in range(len(chain)):
        for status in [-1, 401, 500]:
            yield f"failure-{step}-{status}", "flow", START, chain[:step] + [(status, "", [])]


def num(n):
    return struct.pack("<I", n & 0xffffffff)


def field(s):
    b = s.encode()
    return num(len(b)) + b


def inputs():
    for name, kind, data, replies in cases():
        user = "access_token" if kind == "field" else "r+ é@x"
        msg = field(kind) + field(data) + field(user) + field("fixture&?") + num(len(replies))
        for code, body, headers in replies:
            msg += num(code) + field(body) + num(len(headers))
            for key, value in headers:
                msg += field(key) + field(value)
        yield name, msg


def run(exe):
    names, messages = zip(*inputs())
    buf = subprocess.run([exe], input=b"".join(messages), stdout=subprocess.PIPE, check=True).stdout
    results = {}
    for name in reversed(names):
        peak, size = struct.unpack("<II", buf[-8:])
        results[name] = buf[-size:-8], peak
        buf = buf[:-size]
    assert not buf
    return results


def check_origins(results):
    for name, target in [("same", START), ("foreign-action", "https://b.test/check"),
                         ("federated", "https://sso.test/next"), ("downgrade", "http://b.test/entry"),
                         ("sso-entry", "https://login.test/start")]:
        trace = results[name][0]
        assert b"Authorization" not in trace and b"X-Test" not in trace
        assert trace.count(b"fixture%26%3F") == 1
        pos = trace.index(b"fixture%26%3F")
        assert target.encode() in trace[:pos].rsplit(b"GET", 1)[-1]
        assert b"POST" in trace[:pos].rsplit(b"GET", 1)[-1]


def main():
    with tempfile.TemporaryDirectory() as temp:
        oracle, candidate = Path(temp) / "oracle", Path(temp) / "candidate"
        subprocess.run(["sh", HERE / "build.sh", oracle], check=True)
        expected = run(oracle)
        check_origins(expected)
        if "--baseline" in sys.argv:
            print(len(expected), "SDK cases")
            return
        target = Path(temp) / "target"
        subprocess.run(["cargo", "build", "--locked", "-j", "2", "-p", "xp-core", "--target-dir", target],
                       cwd=ROOT / "rust", check=True)
        lib = target / "debug"
        subprocess.run(["rustc", "--edition=2021", "-O", "--extern", f"xp_core={lib / 'libxp_core.rlib'}",
                        "-L", f"dependency={lib / 'deps'}", HERE / "main.rs", "-o", candidate],
                       cwd=ROOT / "rust", check=True)
        actual = run(candidate)
        check_origins(actual)
        for name in expected:
            if expected[name][0] != actual[name][0]:
                raise SystemExit(f"trace mismatch in {name}")
        print(json.dumps({k: [expected[k][1], actual[k][1]] for k in sorted(expected)}, indent=2))


if __name__ == "__main__":
    main()
