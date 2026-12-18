"""Capture or check all public SDK fields. Emit the same inputs for xp-core tests."""
import argparse
import gzip
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent
SDK = HERE.parents[1] / "freeink-sdk/libs/network"
GOLDEN = HERE / "goldens.json.gz"
EPUB = "application/epub+zip"
DOC = "application/opds-publication+json"
LCP = "application/vnd.readium.lcp.license.v1.0+json"
OPDS = "application/opds+json"


def encode(data):
    return json.dumps(data, separators=(",", ":"), ensure_ascii=False).encode()


def link(href, rel="download", kind=EPUB, **more):
    return dict(href=href, rel=rel, type=kind, **more)


def book(*links, **metadata):
    return dict(metadata={"title": "One", **metadata}, links=list(links))


def nav(i):
    return dict(href=f"/{i}", title=str(i))


def fixtures():
    cases = {}

    def add(name, data, lang="en", rows=64, facets=24):
        body = data if isinstance(data, bytes) else encode(data)
        cases[name] = (rows, facets, lang, body)

    # Adapted from https://specs.opds.io/opds-2.0 sections 2.1, 2.2 and 3.
    add("spec-navigation", dict(metadata=dict(title="Example for navigation"),
        links=[link("http://example.com/opds", "self", OPDS)],
        navigation=[dict(nav("new"), title="New Publications", type=OPDS),
                    dict(nav("popular"), title="Popular Publications", type=OPDS)]))
    moby = book(link("http://example.org/publication.json", "self", DOC),
                link("http://example.org/file.epub"), title="Moby-Dick",
                author="Herman Melville", identifier="urn:isbn:978031600000X",
                language="en", modified="2015-09-29T17:00:00Z")
    moby["images"] = [dict(href=f"http://example.org/cover{s}.jpg", type="image/jpeg")
                      for s in ("", "-small")]
    add("spec-publications", dict(metadata=dict(title="Books"), publications=[moby]))
    add("spec-search", dict(links=[link("search{?query}", "search", OPDS, templated=True)]))

    loan = dict(availability=dict(state="reserved"), holds=dict(total=6, position=2),
                copies=dict(total=3, available=0))
    price = dict(price=dict(value=9.75, currency="EUR"), indirectAcquisition=[dict(type=EPUB)])
    shop = link("/shop", "buy", "text/html", properties=price)
    indirect = link("/indirect", "borrow", DOC, properties=loan)
    lcp = link("/fulfill.lcpl", ["unknown", "borrow"], LCP)
    direct = link("/kepub", "borrow")
    plain = link("/epub/1", "borrow")
    detail = link("/detail", "self", DOC)
    variants = {
        "moby": moby,
        "readium": book(indirect, lcp, description="Inline", author=[dict(name="A"), "B"]),
        "cantook": book(detail, indirect, author=dict(name="Author"), language="fr",
                        publisher="Press", modified="2012", published="2001"),
        "shop": book(detail, shop, shop, published="2001", modified="2002"),
        "price": book(link("/buy", "buy", properties=price), shop),
        "no-currency": book(link("/buy", "buy", properties=dict(price=dict(value=4)))),
        "replace": book(shop, indirect, lcp, direct, plain, link("/other.epub", "borrow")),
        "rank": book(direct, link("/best", ["buy", "open-access"], DOC), plain),
        "plain": book(direct, link("a.epub", "borrow"), direct),
        "direct": book(indirect, direct, lcp, shop),
        "lcp-only": book(lcp),
        "unusable": book(link("", "download"), link("/sample", "http://opds-spec.org/acquisition/sample"),
                         link("/audio", "acquisition", "audio/mp3")),
        "no-title": book(direct, title=""),
        "self": book(detail, detail, author=["First", dict(name="Second")]),
        "ignored": book(dict(link("/x", "subscribe"), properties=dict(unknown=loan),
                             alternate=[direct]), author=[{}, "", ["skip"], dict(name="X")]),
        "localized": book(plain, title={"de": "Titel", "eng": "skip", "EN-us": "First",
                                         "en": "Last", "fr": "Après"}),
        "empty-preferred": book(plain, title={"de": "A", "en": "", "fr": "B"}),
        "long": book(link("x"*900, "buy", properties=dict(price=dict(
            value=1234567890123456789, currency="ABCDEFGHI"), availability=dict(state="z"*40))),
            title="a"*159+"한", author="b"*160, description="c"*2047, identifier="i"*190,
            language="l"*50, publisher="p"*150, published="d"*60),
        "uri": book(*[link("/"+r, "http://opds-spec.org/acquisition"+r)
                      for r in ("/buy", "/subscribe", "/borrow", "", "/open-access")]),
        "nested-rel": book(dict(href="/odd", properties=dict(rel="download"))),
        "replace-loan": book(indirect, link("/open", properties=dict(copies=dict(available=5)))),
    }
    variants["long"]["images"] = [dict(href="C"*950)]
    for name, doc in variants.items():
        add(name, doc)
    add("all", dict(publications=list(variants.values())))
    add("no-lang", variants["localized"], "-")
    add("long-lang", book(title={"en": "A", "abcdefghijk-x": "B"}), "ABCDEFGHIJKL")
    add("pages", dict(metadata=dict(title="P", numberOfItems=33, itemsPerPage=8, currentPage=3),
                      links=[link("/q", "search", templated=False), link("/template", "search", templated=True),
                             link("/{q}", ["search", "next"]), link("/first", ["first", "prev"]),
                             link("/ignored", "previous"), link("/next", "next"), link("/last", "last"),
                             *[link("/"+r, "http://opds-spec.org/"+r) for r in ("shelf", "wishlist", "history")]]))
    add("numbers", b'{"metadata":{"currentPage":-3,"itemsPerPage":2.4,"numberOfItems":3e2},'
        b'"links":[{"href":"a","type":"application/epub+zip","rel":"download","properties":'
        b'{"holds":{"total":-2,"position":4e2},"copies":{"total":5.8,"available":4294967297}}}]}')
    facets = [dict(links=[{}, nav("empty"), *[dict(nav(i), properties=dict(numberOfItems=i))
                  for i in range(-1, 28)]], metadata=dict(title="Sort")), dict(links=[nav("x")])]
    add("facets", dict(facets=facets))
    add("facet-small", dict(facets=facets), facets=3)
    add("facet-none", dict(facets=facets), facets=0)
    group = dict(publications=[{}, *[book(link(str(i))) for i in range(9)]],
                 navigation=[nav("inside")], links=[link("/all", ["self"]), detail], metadata=dict(title="A"))
    groups = [group, {}, dict(metadata=dict(title="B"), links=[detail])]
    top = [nav("A"), nav("all"), nav("stay"), {}, dict(href="no-title"), nav("last")]
    add("groups", dict(navigation=top, groups=groups, publications=[moby]))
    add("groups-first", dict(groups=groups, navigation=top), rows=9)
    add("group-full", dict(navigation=top, groups=groups), rows=8)
    add("cap", dict(navigation=[nav(i) for i in range(90)], publications=[moby]))
    add("books-cap", dict(publications=[variants["long"]]*65))
    add("low", dict(navigation=top*10), rows=8)
    add("too-small", dict(navigation=top), rows=7)
    add("multiple-facets", dict(facets=[
        dict(metadata=dict(title=str(i)), links=[dict(nav(i), rel=["self"],
            properties=dict(numberOfItems=2147483647))]) for i in range(3)]))
    add("search-braces", dict(links=[link("", "next"), link("/x{?q}", ["search", "next"]),
        link("/prev", "previous"), link("/next", "next")]))
    add("late-navigation", dict(groups=[dict(links=[detail], metadata=dict(title="One"))],
        navigation=[nav("One"), nav("Two"), nav("Three")]))
    add("group-without-self", dict(groups=[dict(publications=[moby], metadata=dict(title="One"))],
        navigation=[nav("One")]))
    add("ignored-arrays", dict(groups=[[], dict(links=[[], dict(rel=["self"])])],
        publications=[[], dict(links=[[], direct], metadata=dict(title="A"), images=[[], dict(href="H")])],
        facets=[[], dict(links=[[], dict(href="only")])]))
    add("empty-title-fallback", dict(metadata=dict(title={"de": "", "fr": "first", "eng": "second"})))
    add("title-reset", b'{"metadata":{"title":{"en":""},"title":{"fr":"ok"}}}')
    add("non-epub", book(link("/opaque", "acquisition", "audio/mpeg"), shop))
    add("epub-over-opaque", book(link("/opaque", "download", "audio/mpeg"), link("/paid", "buy")))
    add("holds-only", book(link("1", properties=dict(holds=dict(position=0)))))
    add("copies-only", book(link("1", properties=dict(copies=dict(total=1)))))
    add("state-only", book(link("1", properties=dict(availability=dict(state="ready")))))
    add("long-links", dict(links=[link("/"+"x"*900, ["next", "prev", "first", "last",
        "opds-spec.org/shelf", "opds-spec.org/wishlist", "opds-spec.org/history"])]))
    add("truncated-after-epub", encode(book(plain))[:-1])
    add("mismatch-link", encode(book(plain))[:-3]+b"]]}")
    add("extensions", dict(unknown=dict(links=[plain], groups=groups), navigation=[[], None],
                           metadata=dict(title="ok", author=None, subject=["X"]), links=[[], {}, False]))
    add("dup", b'{"metadata":{"title":"a","title":"b","author":"X","author":"Y"},'
        b'"links":[{"href":"a","href":"b","type":"application/epub+zip","rel":"buy","rel":"download"}]}')
    add("nul", br'{"metadata":{"title\u0000x":"a\u0000b"},"links":[{"rel":"next\u0000x","href":"z"}]}')
    add("escapes", br'{"metadata":{"title":"\uD834\uDD1E \ud800\ud801 \ud803\t\udc00\u00e9\"\b\f\n\r\/\\\q\ud800"}}')
    add("raw", b'{"metadata":{"title":"\xff\x80\n\x01"}}')
    for n in (2047, 2048, 4096):
        add(f"token-{n}", dict(metadata=dict(title="T"*n, description="d"*n), links=[link("x"*n)]))
        add(f"key-{n}", {"metadata": {"title": "T", "k"*n: "new", "currentPage": 1}})
    add("huge-number", b'{"metadata":{"currentPage":'+b"4"*3000+b'}}')
    for n in (31, 32, 33, 900):
        add(f"depth-{n}", b"["*n+b"]"*n)
    for i, data in enumerate([b"", b"{}", b"[]", b"[{}]", b"}{}", b"{]", b'{"a":nulx}',
                              br'{"title":"\u0Z00"}', b'{} trailing', b"null", b"{}{}",
                              b'{"metadata":{"title":"ok"}}["x"', b'{"a":true,"b":false,"c":null}']):
        add(f"syntax-{i}", data)
    # Exercise skipped subtrees in every scope, including nested link objects.
    noise = dict(unknown={}, other=[], ignored=12, text="skip", flag=True)
    mixed = dict(price=dict(price["price"], ignored=2, text="?"),
                 availability=dict(other="x", state="ready"),
                 holds=dict(other=1), copies=dict(other=2), nested={})
    odd = dict(book(dict(link("/x", ["buy"], properties=mixed), **noise),
                    author=[dict(other="z", name="Real")], **noise),
               images=[[], dict(href="C", **noise)], **noise)
    add("mixed", odd)
    add("mixed-feed", dict(groups=[dict(metadata=dict(other="name"), publications=[odd], **noise)],
        facets=[dict(metadata=dict(other="name"), links=[dict(nav(1), properties=noise, **noise)], **noise)],
        publications=[book(dict(detail, href=""), detail, shop),
                      book(dict(shop, properties={}), detail), book(dict(shop, properties=dict(price=dict(value=1))), detail)]))
    add("shop-no-price", book(dict(shop, properties={})))
    add("shop-no-currency", book(dict(shop, properties=dict(price=dict(value=1)))))
    add("repeated-rels", dict(links=[link(str(i), ["next","first","last","previous",
        "opds-spec.org/shelf","opds-spec.org/history","opds-spec.org/wishlist"]) for i in range(2)]))
    add("upper-region", dict(metadata=dict(title={"FR": "Oui", "EN-GB": "Yes"})), "EN")
    add("upper-fallback", dict(metadata=dict(title={"DE": "Ja", "FR": "Oui"})), "EN")
    add("oversize-object", b"{"*33 + b"}"*33)
    add("array-literals", b'[true,false,null,0,-7,1E+2,4e-1]')
    add("stray-array", b"]")
    add("mismatched-array", b'{"links":[{]]}')
    add("bad-surrogate", br'{"metadata":{"title":"\ud801\u0000\udfff\ud800\uE000"}}')
    add("language-tag", dict(metadata=dict(title={"fr": "A", "en-GB": "B"})), "en-GB")
    add("non-rel", dict(links=[dict(link("/download"), other=["buy"]), [dict(rel="borrow")]]))
    add("unclosed-links-flag", b'{"links":[}}')
    add("group-other-rel", dict(groups=[dict(links=[plain, detail], navigation=[nav("B")])]))
    add("duplicate-author", b'{"publications":[{"metadata":{"title":"One","author":"A","author":"B"},'
        b'"links":[{"rel":"self","type":"text/html","href":"shop"},'
        b'{"rel":"download","type":"application/epub+zip","href":"file"}]}]}')
    # Every prefix, including delimiters, partial escapes, values and closed rows.
    for name, data in [("detail", encode(variants["cantook"])),
                       ("feed", encode(dict(navigation=[nav(1)], groups=[dict(
                           publications=[book(plain)], links=[detail])], facets=[dict(links=[nav(1)])]))),
                       ("escape", br'{"metadata":{"title":"\ud83d\ude00"}}')]:
        for i in range(len(data)):
            add(f"cut-{name}-{i}", data[:i])
    return cases


def sdk(cases):
    with tempfile.TemporaryDirectory() as tmp:
        exe = Path(tmp) / "oracle"
        subprocess.run(["c++", "-std=c++17", "-Wall", "-Wextra", "-I.", "-I../expat_compat/stubs",
                        f"-I{SDK}/Opds/include", f"-I{SDK}/Opds/src", f"-I{SDK}/JsonSax/include",
                        "ConsumerOracle.cpp", SDK/"Opds/src/OpdsParser.cpp", SDK/"Opds/src/Opds2Parser.cpp",
                        SDK/"JsonSax/src/StreamingJsonParser.cpp", "-lexpat", "-o", exe], cwd=HERE, check=True)
        wire = b"".join(f"{r} {f} {lang} {len(body)}\n".encode()+body for r, f, lang, body in cases.values())
        lines = subprocess.check_output([exe], input=wire).decode().splitlines()
    if len(lines) != 6*len(cases):
        raise ValueError("incomplete SDK output")
    result = {}
    for i, (name, args) in enumerate(cases.items()):
        schedules = lines[i*6:i*6+6]
        if len(set(schedules)) != 1:
            raise ValueError(f"chunk-dependent SDK output for {name}")
        peak, fields = schedules[0].split("|", 1)
        result[name] = [hashlib.sha256(args[-1]).hexdigest(), fields, int(peak)]
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--capture", action="store_true")
    mode.add_argument("--cases", action="store_true")
    args = parser.parse_args()
    cases = fixtures()
    if args.capture:
        if GOLDEN.exists():
            raise FileExistsError(GOLDEN)
        result = sdk(cases)
        with GOLDEN.open("xb") as out:
            out.write(gzip.compress(encode(result), mtime=0))
    else:
        saved = json.loads(gzip.decompress(GOLDEN.read_bytes()))
        if saved.keys() != cases.keys():
            raise ValueError("fixture names changed")
        if not args.cases:
            result = sdk(cases)
        for name, (rows, facets, lang, body) in cases.items():
            digest, fields, peak = saved[name]
            if hashlib.sha256(body).hexdigest() != digest:
                raise ValueError(f"changed input for {name}")
            if args.cases:
                print(name, rows, facets, lang, body.hex(), fields, peak)
            elif result[name][:2] != [digest, fields]:
                raise ValueError(f"SDK mismatch for {name}")
    if not args.cases:
        print(f"{len(cases)} SDK inputs x 6 schedules")
