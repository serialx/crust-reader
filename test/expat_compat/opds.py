"""Compare Rust OPDS output with immutable fixtures and fresh SDK runs."""
import gzip
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile

from oracle import CHUNKS, ROOT, fixtures


def extras():
    def link(rel, href, mime="application/epub+zip"):
        return f'<link rel="{rel}" href="{href}" type="{mime}"/>'

    def feed(body):
        return "feed-total", f"<feed>{body}</feed>".encode()

    def entry(body):
        return "<entry><title>A<i>B</i>C</title>" + body + "</entry>"

    lcp = "application/vnd.readium.lcp.license.v1.0+json"
    purchase = '<link rel="buy" href="/shop" type="application/epub+zip"><price currency="ABCDEFGHI">123456789012345678</price></link>'
    links = [
        link("subsection", "/nav", "application/atom+xml;profile=opds"),
        link("sample", "/skip"),
        purchase,
        link("borrow", "/loan", lcp),
        link("borrow", "/converted"),
        link("borrow", "/epub/direct"),
        link("download", "/access", lcp),
        link("download", "/final.epub"),
    ]
    yield feed("".join(entry("".join(links[:i])) for i in range(1, len(links) + 1)))
    yield feed(entry(links[0] + '<summary>skip</summary><content><b>one</b><i>two</i> &lt;em&gt;three&lt;/em&gt;</content>'
                     '<summary>also skipped</summary><author><name>A</name><name>B</name></author>'
                     + link("opds-spec.org/image/thumbnail", "/thumb", "image/jpeg")
                     + link("opds-spec.org/image", "/full", "image/jpeg")
                     + link("opds-spec.org/image/thumbnail", "/other", "image/jpeg")))
    yield feed(entry(links[0]) * 65 + entry(links[1]) * 5 + entry(links[7]) * 2)
    yield feed("".join(f'<link rel="opds-spec.org/facet" title="Title" href="/{i}" ns:count="1234567890123" ns:facetGroup="g{i // 2}"/>'
                       for i in range(28)))
    yield feed('<link rel="search" href="q={searchTerms}"/><link rel="search" href="desc"/>'
               '<startIndex> +3</startIndex><itemsPerPage>2junk</itemsPerPage><totalResults>11</totalResults>'
               + entry(links[0] + links[2] + '<link href="bad" type="application/epub+zip" rel="buy"/>'))
    long = "한" * 900
    yield feed(link("next", long) + entry(link("download", long) + f"<id>{long}</id><title>{long}</title>"
               f"<author><name>{long}</name></author><summary>{long}</summary>"))
    yield feed('<title>Good</title>' + entry(links[0]) + '<entry><title>bad</entry>')
    yield "feed-total", b"\xef\xbb\xbf \t\n"
    yield feed('<title>before</title>' + link("opds-spec.org/facet", "/skip") + entry(links[0]) + '<title>after</title>')
    yield feed('<itemsPerPage>3</itemsPerPage><startIndex>4294967303</startIndex><totalResults>1000000000000000</totalResults>')
    for sign in ("+", "-"):
        yield feed('<itemsPerPage>1</itemsPerPage><title><totalResults>' + sign + '9' * 80 + '</totalResults></title>')
    yield "feed-total", b"<feed><entry><title>x</title><link rel='buy' href='broken"
    yield "feed-total", b"<feed>\x00</feed>"
    yield "feed-total", "<feed><title>Unicode</title></feed>".encode("utf-16")
    for size in (768, 769, 4096):
        template = "{searchTerms}".rjust(size, "x")
        yield "search", f'<d><Url template="{template}"/><Url template="fallback/{{searchTerms}}"/></d>'.encode()
    yield "search", b'<d><Url template="{searchTerms}"/><Url type="atom+xml" template="2{searchTerms}"/><Url type="atom+xml" template="3{searchTerms}"/></d>'
    yield "search", b'<d><Url template="{searchTerms}"/><unfinished'


def compare(name, actual, expected):
    if actual != expected:
        offset = next((i for i, (a, b) in enumerate(zip(actual, expected)) if a != b),
                      min(len(actual), len(expected)))
        raise AssertionError(f"{name} at byte {offset}: Rust {actual[offset:offset + 60]!r}, SDK {expected[offset:offset + 60]!r}")


def check(path, rust, baseline, adapter):
    def run(binary, mode, chunk):
        return subprocess.check_output([binary, mode, path, str(chunk)])

    golden = json.loads(gzip.decompress((ROOT / "goldens.json.gz").read_bytes()))
    counts = dict(feed=0, search=0, json=0, catalog=0)
    denied = 0
    for name, (mode, data) in fixtures().items():
        path.write_bytes(data)
        for chunk in CHUNKS:
            key = f"{name}/{chunk}"
            expected = golden[key]
            assert expected["input_sha256"] == hashlib.sha256(data).hexdigest()
            # Plugin XML remains an SDK consumer. Only OPDS goes to O1.
            actual = run(adapter if mode == "catalog" else rust, mode, chunk)
            backend = mode
            if actual.startswith(b"JSON\n"):
                assert name == "json_sniff"
                compare(key, actual[5:], data)
                actual = run(adapter, "feed", chunk)
                backend = "json"
            counts[backend] += 1
            compare(key, actual, expected["output"].encode())
        if name in ("prices_facets", "caps", "search", "long_fields"):
            denied += int(run(rust, "deny-" + mode, 31))
    assert len(golden) == sum(counts.values()) == 180
    print("SDK goldens by backend", counts)
    for chunk in CHUNKS:
        path.write_bytes(b"\xef\xbb\xbf\v\f \r\n{ \n }")
        compare("JSON after BOM", run(rust, "feed", chunk), b"JSON\n{ \n }")
    extended = 0
    for i, (mode, data) in enumerate(extras()):
        path.write_bytes(data)
        for chunk in CHUNKS:
            compare(f"extra {i}/{chunk}", run(rust, mode, chunk), run(baseline, mode, chunk))
            extended += 1
    templates = [
        b"/?q={searchTerms}&page={startPage?}", b"s{?query,title,author}",
        b"{&page,atom:searchTerms?,q}", b"{q:2}/{q*}/{query}/{bad}", b"{{q}}{broken",
        b"{?x,y}{?q,query}{&query*}{?query:5}", b"{?}{q}{q}{q}{q}", b"{a:q*}{atom:searchTerms:3}",
    ]
    for template in templates:
        path.write_bytes(template + bytes(range(256)))
        compare(template, run(rust, "template", len(template)), run(baseline, "template", len(template)))
        denied += int(run(rust, "deny-template", len(template)))
    print(f"{extended} extra feed/description cases, {len(templates)} templates, {denied} denied allocations")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as folder:
        check(Path(folder) / "input", *sys.argv[1:])
