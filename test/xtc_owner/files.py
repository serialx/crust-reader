"""Compare file faults against the frozen parser, progress reader and cover golden."""
import gzip
import importlib.util
from pathlib import Path
import re
import subprocess
import sys
import tempfile

here = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("fixtures", here.parent / "xtc_diff/generate.py")
fixtures = importlib.util.module_from_spec(spec)
spec.loader.exec_module(fixtures)
golden = gzip.decompress((here.parent / "book_io/xtc-golden.txt.gz").read_bytes())
native, paths = sys.argv[1:]
pairs = 0


def compare(expected, actual, planted):
    global pairs
    if expected != actual:
        raise AssertionError((expected, actual))
    if expected == planted:
        raise AssertionError("planted fault escaped")
    pairs += 1


with tempfile.TemporaryDirectory() as directory:
    book = Path(directory) / "book.xtc"
    for depth in (1, 2):
        data = fixtures.book(depth)
        for fault in ("missing", "seek", "truncated"):
            book.write_bytes(data[:-1] if fault == "truncated" else data)
            old, new, bad = (subprocess.check_output([native, book, fault, side])
                             for side in ("native", "candidate", "planted"))
            assert b"result 0 " in old
            if fault == "seek":
                assert b"io seek book.xtc 480 1" in old
            if fault == "truncated":
                assert b"163b60" in old  # First three bytes of the third tile.
            compare(old, new, bad)

        book.write_bytes(data)
        result = subprocess.check_output([native, book, "retry", "candidate"])
        assert result.count(b"io open-write /cache/xtc_key/cover.bmp") == 2
        assert b"io open-write /cache/xtc_key/cover.bmp 0 1" in result
        original = golden.split(f"fixture {depth} 9 11 False 0\n".encode())[1]
        expected = original.split(b"file /cache/xtc_key/cover.bmp\n")[1].splitlines()[0]
        actual = re.search(rb"^cover ([0-9a-f]+)$", result, re.M)[1]
        bad = subprocess.check_output([native, book, "retry", "planted"])
        compare(expected, actual, re.search(rb"^cover ([0-9a-f]+)$", bad, re.M)[1])

    for size in range(10):
        for prefix in (b"\x01\x02\x03\x04", b"\xff" * 4):
            book.write_bytes((prefix + b"dirty!")[:size])
            old = subprocess.check_output([native, book, "dirty", "native"])
            new = subprocess.check_output([paths, book])
            compare(old, new, subprocess.check_output([paths, book, "planted"]))

print(f"{pairs} paired faults matched and {pairs} planted differences rejected")
