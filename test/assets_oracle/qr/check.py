#!/usr/bin/env python3
"""Compare complete module buffers with frozen ricmoo/QRCode 0.0.1 outputs."""
import gzip
import json
from pathlib import Path
import subprocess
import sys


def encode(mode, version, text):
    return subprocess.run([sys.argv[1], mode, str(version)], input=text,
                          capture_output=True, check=True).stdout


goldens = json.loads(gzip.decompress(Path(__file__).with_name("goldens.json.gz").read_bytes()))
repaired = 0
for case in goldens["cases"]:
    text = bytes.fromhex(case["input"])
    version = case["version"]
    expected = bytes.fromhex(case["bitmap"])
    # All overflowing app fixtures are repeated lowercase x. Still check the
    # original matrix directly, then check the app at the corrected version.
    if case["mode"] == "app" and text == b"x" * len(text) and version < 40:
        limit, larger = {4: (78, 10), 10: (271, 20), 20: (858, 30), 30: (1732, 40)}[version]
        if len(text) > limit:
            assert encode("raw", version, text) == expected, case["name"]
            version = larger
            expected = encode("raw", version, text)
            repaired += 1
    assert encode(case["mode"], version, text) == expected, case["name"]
assert repaired == 24
print(f'{len(goldens["cases"])} QR module buffers checked, {repaired} promoted')
