"""Byte comparison stays inside the executable. Never print request material."""
from pathlib import Path
import json
import os
import struct
import subprocess
import tempfile
import sys

HERE = Path(__file__).resolve().parent
ROOT = "https://a.test/feed"
FOREIGN = "https://b.test/elsewhere"
FEED = (200, '<feed><title>OK</title><entry><title>Books</title>'
             '<link type="application/atom+xml" href="/books"/></entry></feed>', [])
JSON = (200, '{"metadata":{"title":{"en":"Books","fr":"Livres"}},'
             '"links":[{"rel":"next","href":"?page=2"}],'
             '"navigation":[{"title":"Browse","href":"/browse"}]}', [])
DENIED = (401, "", [])
BASIC = (401, "", [("www-authenticate", 'Basic realm="books"')])
TOKENS = ("old", "refresh +%", "https://a.test/session")
TOKEN = (200, '{"access_token":"new","refresh_token":"rotated"}', [])
FORM = '<form><input name=user><input type=password name=p></form>'


def redirect(url, *cookies):
    return 302, "", [("location", url)] + [("set-cookie", value) for value in cookies]


def challenge(kind, url, refresh="", basic=False):
    links = [{"rel": "authenticate", "href": url}]
    if refresh:
        links.append({"rel": "refresh", "href": refresh})
    return 401, json.dumps({"authentication": [{"type": "auth/oauth/" + kind, "links": links}]}), BASIC[2] if basic else []


def cases(wolf):
    def case(name, *steps, kind="feed", url=ROOT, tokens=("", "", ""), user="r+ é", password="fixture&?", lang="fr-CA,en;q=0.8",
             root=ROOT, headers=("X-Proxy", "one", "X-Other", "two")):
        return name, (kind, url, user, password, lang, *tokens, root, *headers), steps

    yield case("initial-basic", FEED)
    for size in (15, 16, 23, 24, 255, 1024):
        yield case(f"request-text-{size}", redirect("/next"), FEED, url=ROOT + "a" * size,
                   headers=("X-First", "a" * size, "X-Last", "b" * size))
    yield case("language-json", JSON)
    yield case("reload-releases-old-rows", JSON, FEED, kind="reload")
    yield case("parser-reset-atom-to-json", (1401, FEED[1], []), BASIC, JSON)
    yield case("parser-reset-json-to-atom", (1401, JSON[1], []), BASIC, FEED)
    yield case("late-fetch-failure", (1500, FEED[1], []))
    yield case("status-500", (500, "unavailable", []))
    yield case("no-language", JSON, lang="")
    yield case("guest", FEED, user="", password="")
    yield case("same-origin-with-userinfo", JSON, url="HTTPS://x@A.TEST:443/catalog")
    yield case("basic-foreign-withheld", FEED, url=FOREIGN)
    yield case("bearer-foreign-withheld", JSON, tokens=TOKENS, url=FOREIGN)
    yield case("custom-headers-foreign-withheld", FEED, url="http://a.test/feed", user="")
    yield case("foreign-401", DENIED, url=FOREIGN, tokens=TOKENS)
    yield case("redirected-401", redirect(FOREIGN), DENIED, tokens=TOKENS)
    yield case("redirected-probe", DENIED, redirect(FOREIGN), BASIC)
    yield case("redirect-back", redirect(FOREIGN), redirect(ROOT), FEED, tokens=TOKENS)
    yield case("redirected-basic-withheld", redirect(FOREIGN), FEED)
    yield case("same-origin-redirect", redirect("/next"), DENIED, BASIC, JSON)
    yield case("redirect-limit", *([redirect("/more")] * 6))
    yield case("probe-not-401", DENIED, FEED)
    yield case("missing-user", DENIED, BASIC, user="")
    yield case("missing-password", DENIED, BASIC, password="")
    yield case("rejected-basic-retry-limit", DENIED, BASIC, DENIED, BASIC, DENIED)
    yield case("quoted-comma-and-param", DENIED, (401, "", [("www-authenticate", 'Bearer realm="x, Basic y", Basic =foo')]))
    yield case("multiple-challenges", DENIED, (401, "", [("www-authenticate", 'Digest realm="a,b"'), ("www-authenticate", "bASic realm=test")]), FEED)
    yield case("basic-document", DENIED, (401, '{"authentication":[{"type":"auth/basic"}]}', []), JSON)
    yield case("truncated-after-basic", DENIED, (401, '{"authentication":[{"type":"auth/basic"},' + " " * 9000, []), JSON)
    basic = '{"authentication":[{"type":"auth/basic"}]}'
    yield case("probe-exact-cap", DENIED, (401, basic.rjust(8192), []), FEED)
    yield case("probe-over-8192", DENIED, (401, " " * 8192 + '{"authentication":[{"type":"auth/basic"}]}', []))
    oauth = challenge("password", "login path?x=%20", "/refresh", True)
    yield case("password-relative-and-refresh", DENIED, oauth, TOKEN, JSON)
    yield case("password-foreign-host", DENIED, challenge("password", FOREIGN), TOKEN, FEED)
    yield case("password-plain-http", DENIED, challenge("password", "http://a.test/token"), TOKEN, JSON)
    yield case("password-no-refresh", DENIED, oauth, (200, '{"access_token":"access"}', []), FEED)
    mixed = json.loads(oauth[1])
    mixed["authentication"].insert(0, json.loads(challenge("implicit", "/login")[1])["authentication"][0])
    yield case("password-before-implicit-and-basic", DENIED, (401, json.dumps(mixed), BASIC[2]), TOKEN, FEED)
    yield case("password-rejected-no-basic-fallback", DENIED, oauth, DENIED)
    yield case("token-no-redirect", DENIED, oauth, redirect(FOREIGN))
    yield case("token-then-parse-error", DENIED, oauth, TOKEN, (200, "<bad>", []))
    yield case("token-cap", DENIED, oauth, (200, " " * 4096 + TOKEN[1], []))
    yield case("token-missing", DENIED, oauth, (200, "{}", []))
    yield case("rotated-refresh", DENIED, TOKEN, FEED, tokens=TOKENS)
    yield case("keep-refresh", DENIED, (200, '{"access_token":"new"}', []), JSON, tokens=TOKENS)
    yield case("dead-refresh", DENIED, DENIED, BASIC, JSON, tokens=TOKENS)
    yield case("dead-refresh-login-fails", DENIED, (200, "{}", []), DENIED, tokens=TOKENS)
    yield case("refresh-only-first-attempt", DENIED, TOKEN, DENIED, oauth, TOKEN, DENIED, tokens=TOKENS)
    yield case("refresh-then-probe-fails", DENIED, TOKEN, DENIED, DENIED, tokens=TOKENS)
    yield case("refresh-missing-endpoint", DENIED, BASIC, FEED, tokens=("old", "refresh", ""))
    yield case("refresh-foreign-endpoint", DENIED, TOKEN, JSON, tokens=("expired", "rotate", FOREIGN))
    yield case("parse-cancel", (200, "<feed></wrong>" + "a" * 600, []))
    yield case("empty", (200, "", []))
    yield case("unreachable", (0, "", []))
    yield case("parse-after-auth", DENIED, BASIC, (200, "<feed>", []))
    yield case("download-basic", BASIC, kind="download")
    yield case("download-foreign", kind="download", url=FOREIGN, tokens=TOKENS)
    yield case("download-refresh", TOKEN, kind="download", tokens=TOKENS)
    yield case("download-rejected", DENIED, kind="download")
    # Browser transfers of the switched path: book with its one retry,
    # cover and LCP license, each with the catalog's credentials.
    book = (200, "PK\x03\x04book", [])
    yield case("book-guest", book, kind="book", user="", password="")
    yield case("book-basic", book, kind="book")
    yield case("book-bearer", book, kind="book", tokens=TOKENS)
    yield case("book-refresh-retry", DENIED, TOKEN, book, kind="book", tokens=TOKENS)
    yield case("book-retry-once", DENIED, TOKEN, DENIED, kind="book", tokens=TOKENS)
    yield case("book-foreign-no-retry", DENIED, kind="book", url=FOREIGN, tokens=TOKENS)
    yield case("book-plain-http-no-retry", DENIED, kind="book", url="http://a.test/book.epub", tokens=TOKENS)
    yield case("book-redirected-no-retry", redirect(FOREIGN), DENIED, kind="book", tokens=TOKENS)
    yield case("book-not-401", (403, "", []), kind="book", tokens=TOKENS)
    # A real 401 whose retry sign-in fails without a memory fault: the
    # first transfer's Unauthorized result stays, and no second transfer.
    yield case("book-sign-in-rejected", DENIED, DENIED, kind="book")
    yield case("book-sign-in-missing-user", DENIED, BASIC, kind="book", user="")
    yield case("book-refresh-rejected", DENIED, DENIED, DENIED, kind="book", tokens=TOKENS)
    yield case("cover-basic", (200, "jpeg", []), kind="cover")
    yield case("cover-bearer", (200, "jpeg", []), kind="cover", tokens=TOKENS)
    yield case("cover-foreign", (200, "jpeg", []), kind="cover", url=FOREIGN, tokens=TOKENS)
    yield case("cover-plain-http", (200, "jpeg", []), kind="cover", url="http://a.test/c.jpg", tokens=TOKENS)
    yield case("license-basic", (200, '{"id":"x"}', []), kind="license")
    yield case("license-bearer", (200, '{"id":"x"}', []), kind="license", tokens=TOKENS)
    yield case("license-foreign", (200, '{"id":"x"}', []), kind="license", url=FOREIGN, tokens=TOKENS)
    yield case("license-denied", DENIED, kind="license", tokens=TOKENS)
    yield case("description", (200, '<OpenSearchDescription><Url type="application/atom+xml" template="/s?q={searchTerms}"/></OpenSearchDescription>', []), kind="description", tokens=TOKENS)
    yield case("description-cancel", (200, "<a></wrong>" + "b" * 600, []), kind="description")
    yield case("description-denied", DENIED, kind="description")
    pub = '{"metadata":{"title":{"en":"Books","fr":"Livres"}},"links":[{"rel":"acquisition","type":"application/epub+zip","href":"x y.epub"}]}'
    yield case("publication-late-failure", (1500, pub, []), kind="publication")
    yield case("indirect-late-failure", (1500, pub, []), kind="indirect")
    yield case("publication-foreign-withheld", (200, pub, []), kind="publication", tokens=TOKENS, url=FOREIGN)
    for kind in ("publication", "indirect"):
        yield case(kind, (200, pub, []), kind=kind, tokens=TOKENS)
        yield case(kind + "-exact-cap", (200, pub.rjust(16384) + "extra", []), kind=kind)
        yield case(kind + "-over-cap", (200, " " * 16384 + pub, []), kind=kind)
        yield case(kind + "-denied", DENIED, kind=kind)
    # The shipping set-up of Opds::connect: inactive header rows, a server
    # URL that normalizes, a plain HTTP server, and the token key with an
    # empty user name.
    yield case("headers-first-inactive", FEED, headers=("", "skip", "X-Other", "two"))
    yield case("headers-none", JSON, headers=("", "a", "", "b"), tokens=TOKENS)
    yield case("book-headers-inactive", DENIED, TOKEN, book, kind="book", tokens=TOKENS, headers=("", "x", "X-Other", "two"))
    yield case("root-userinfo-normalized", DENIED, BASIC, FEED, root="HTTPS://x@A.TEST:443/feed")
    yield case("book-root-userinfo-retry", DENIED, TOKEN, book, kind="book", tokens=TOKENS, root="HTTPS://x@A.TEST:443/feed")
    yield case("plain-http-server-basic", DENIED, BASIC, FEED, url="http://a.test/feed", root="http://a.test/feed")
    yield case("plain-http-server-bearer", JSON, url="http://a.test/feed", root="http://a.test/feed", tokens=TOKENS)
    yield case("plain-http-server-refresh", DENIED, TOKEN, JSON, url="http://a.test/feed", root="http://a.test/feed",
               tokens=("old", "r", "http://a.test/session"))
    yield case("book-plain-http-server-retry", DENIED, TOKEN, book, kind="book", url="http://a.test/b.epub",
               root="http://a.test/feed", tokens=("old", "r", "http://a.test/session"))
    yield case("guest-token-key", DENIED, TOKEN, FEED, user="", password="", tokens=TOKENS)
    yield case("book-redirect-then-ok", redirect("/b2.epub"), book, kind="book", tokens=TOKENS)
    yield case("book-redirect-foreign-basic", redirect(FOREIGN), book, kind="book")
    yield case("book-password-login-retry", DENIED, oauth, TOKEN, book, kind="book")
    login = challenge("implicit", "/login", basic=True)
    if not wolf:
        yield case("no-wolfssl-no-request", DENIED, login)
        return
    done = redirect("opds://authorize/#access_token=demo%2B%26")
    page = (200, FORM, [("set-cookie", "a=1"), ("set-cookie", "b=2"), ("set-cookie", "a=3")])
    yield case("implicit-ordered-cookies", DENIED, login, page, done, JSON)
    yield case("implicit-foreign-entry", DENIED, challenge("implicit", FOREIGN), page, done, JSON)
    yield case("implicit-foreign-redirect", DENIED, login, redirect(FOREIGN), page, done, FEED)
    yield case("implicit-foreign-action", DENIED, login, (200, FORM.replace("<form>", '<form action="https://b.test/post">'), []), done, FEED)
    yield case("implicit-plain-http", DENIED, login, redirect("http://a.test/login"), page, done, JSON)
    yield case("implicit-plain-http-action", DENIED, login, (200, FORM.replace("<form>", '<form action="http://b.test/post">'), []), done, JSON)
    yield case("implicit-64-headers", DENIED, login, (200, FORM, [("set-cookie", f"c{i}=v") for i in range(64)]), done, JSON)
    yield case("implicit-rejected", DENIED, login, page, page)
    yield case("implicit-too-many-hops", DENIED, login, *([redirect("/login")] * 10))
    yield case("implicit-page-cap", DENIED, login, (200, " " * 16384 + FORM, []))
    # Http::hop through downloadBook's one retry, and on a plain HTTP server.
    yield case("book-implicit-retry", DENIED, login, page, done, book, kind="book")
    yield case("implicit-plain-http-server", DENIED, login, page, done, JSON, url="http://a.test/feed", root="http://a.test/feed")


def num(n):
    return struct.pack("<I", n)


def field(s):
    data = s.encode()
    return num(len(data)) + data


def run(directory, store_oracle=None):
    subprocess.run([directory / "wolf", "--sizes"], stdout=sys.stderr, check=True)
    writes = directory / "persisted.jsonl"
    writes.unlink(missing_ok=True)
    env = dict(os.environ, OPDS_PERSIST_OUT=str(writes))
    peaks = {}
    for wolf in (True, False):
        exe = directory / ("wolf" if wolf else "plain")
        for name, fields, replies in cases(wolf):
            if name in peaks:
                continue
            data = b"".join(map(field, fields)) + num(len(replies))
            for status, page, headers in replies:
                data += num(status) + field(page) + num(len(headers))
                for key, value in headers:
                    data += field(key) + field(value)
            result = subprocess.run([exe], input=data, stdout=subprocess.PIPE, env=env)
            if result.returncode:
                raise SystemExit("failed " + name)
            peaks[name] = list(map(int, result.stdout.split()))
    print(json.dumps(peaks, indent=2))
    # Fault sweep columns: no fault is absorbed, and every book case that
    # reaches the retry sign-in had faults injected inside it, each ending
    # with the memory error (Oracle.cpp asserts the latter per fault).
    assert all(row[3] == 0 for row in peaks.values()), "absorbed allocation faults"
    signing = [name for name, row in peaks.items() if row[4]]
    print(f"{sum(peaks[n][4] for n in signing)} faults inside the download sign-in of "
          f"{len(signing)} book cases ended with the memory error", file=sys.stderr)
    if store_oracle:
        # Replay every case's token writes on OPDS_TOKENS.put and on
        # settings/browser.rs put_tokens, comparing the file after each.
        lines = writes.read_text()
        out = subprocess.run([store_oracle, "opds-credentials"], input=lines, text=True,
                             stdout=subprocess.PIPE, check=True).stdout.splitlines()
        assert len(out) == lines.count("\n") and all(json.loads(r)["valid"] for r in out)
        total = sum(json.loads(r)["writes"] for r in out)
        print(f"token files matched native bytes for {len(out)} writing cases, {total} writes", file=sys.stderr)


if __name__ == "__main__":
    import order
    # --store-oracle: the test/settings_store oracle binary (run.py --build).
    oracle = sys.argv[sys.argv.index("--store-oracle") + 1] if "--store-oracle" in sys.argv else None
    with tempfile.TemporaryDirectory() as temp:
        order.run(Path(temp))
        subprocess.run(["sh", HERE / "build.sh", temp], check=True)
        run(Path(temp), oracle)
