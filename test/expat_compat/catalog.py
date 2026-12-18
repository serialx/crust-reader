"""Compare streaming plugin rows, including partial results on failure."""
import gzip
import json
from pathlib import Path
import subprocess
import sys
import tempfile

from opds import compare
from oracle import CHUNKS, ROOT, fixtures


def cases():
    for name, (mode, data) in fixtures().items():
        if mode == "catalog":
            yield name, mode, data

    def dav(body):
        return ("<root>" + body + "</root>").encode()

    for name, url in [
        ("relative", "Caf%C3%A9+Book.EpUb"), ("absolute", "https://cdn.example/b.epub"),
        ("root", "/other/%23%20a.epub"), ("self", "https://other.example/books///"),
        ("extension", "ignored.txt"), ("escape", "bad%2x%00.epub"), ("empty", ""),
    ]:
        yield name, "catalog", dav(f"<response><href> {url} </href></response>")
    yield "attr", "catalog-attributes", dav(
        '<response id=" 7 "><link href="book.epub"/><link href="second.epub"/>'
        '<displayname>A<b>B</b>C</displayname><author>Ann</author></response>'
        '<response><link/><link href="ignored.epub"/></response>'
        '<response><link href="folder/"/><collection/></response>')
    for n in (768, 769):
        yield f"attr-{n}", "catalog", dav(f'<response id="{"x" * n}"><href>a.epub</href></response>')
    for n in (32, 33):
        yield f"depth-{n}", "catalog", b"<r>" * n + b"</r>" * n
    yield "budget", "catalog", dav(("<response><href>a.epub</href><author>" + "a" * 768
                                     + "</author></response>") * 90)
    yield "filtered-cap", "catalog", dav("<response/>" * 200 + "<response><href>b.epub</href></response>")

    def encoded(value):
        return json.dumps(value, separators=(",", ":")).encode()

    book = dict(title="Café 📖", authors=[dict(name="Ann"), dict(name="Bob")], id=-17,
                link=dict(url="/A"), version="1.0", base="/b", files=["a", "b/c", None, 7])
    yield "bundle", "catalog-json", encoded([book, {}, book])
    yield "nested", "catalog-nested", encoded(dict(items=[{}], _embedded=dict(items=[book])))
    yield "empty-first", "catalog-json", b'[{"id":"","id":"second","id":3,"title":false}]'
    yield "array-index", "catalog-json", b'[{"authors":[null,{"name":"skip"}],"id":1.75e+3}]'
    yield "truncated", "catalog-json", b'[{"title":"kept"},{"title":"unfinished'
    yield "mismatch", "catalog-json", b'[{"title":"kept"}}]'
    yield "bad-escape", "catalog-json", br'[{"title":"\u010z"}]'
    yield "json-budget", "catalog-json", encoded([dict(title="a" * 1024)] * 65)
    for n in (32, 33):
        yield f"nest-{n}", "catalog-json", b"[" * n + b"]" * n
    for n in (128, 129):
        yield f"key-{n}", "catalog-json", encoded([{"x" * n: 1}])
    for n in (2047, 2048):
        yield f"token-{n}", "catalog-json", encoded([dict(title="x" * n, id=2)])
    for n in (64, 65):
        yield f"files-{n}", "catalog-json", encoded([dict(files=["file"] * n)])
    for n in (240, 241):
        yield f"file-{n}", "catalog-json", encoded([dict(files=["x" * n])])


def check(path, rust, sdk):
    golden = json.loads(gzip.decompress((ROOT / "goldens.json.gz").read_bytes()))
    checked = denied = 0
    for name, mode, data in cases():
        path.write_bytes(data)
        for chunk in CHUNKS:
            args = [mode, path, str(chunk)]
            key = f"{name}/{chunk}"
            expected = subprocess.check_output([sdk, *args])
            if name.startswith("dav"):
                compare(key, expected, golden[key]["output"].encode())
            compare(key, subprocess.check_output([rust, *args]), expected)
            checked += 1
            if name in ("dav", "attr", "bundle", "nested", "token-2047", "files-64"):
                denied += int(subprocess.check_output([rust, "deny-" + mode, path, str(chunk)]))
    print(f"{checked} comparisons, {denied} allocation failures injected")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as folder:
        check(Path(folder) / "input", *sys.argv[1:])
