"""Build the frozen oracle and the proposed planes only in the host test tree."""

import hashlib
import os
import struct
import subprocess
import tempfile
from pathlib import Path

from corpus import HERE, ROOT, metadata, pack, pictures
from pool import unique

FROZEN = "1160565c3579e2497695d505bafd25603b96330a3d1b304d83f9b31868d52731"


def train(cache, data):
    source = ROOT / "lib/EpdFont/scripts/train.rs"
    key = hashlib.sha256(source.read_bytes() + data).hexdigest()
    cache.mkdir(parents=True, exist_ok=True)
    path = cache / (key + ".streams")
    if path.exists():
        print("Noto trainer cache hit", key)
        return path.read_bytes()
    with tempfile.TemporaryDirectory(dir=cache) as tmp:
        exe = Path(tmp) / "train"
        subprocess.run(["rustc", "--edition=2021", "-O", source, "-o", exe],
                       check=True, cwd=ROOT/"rust")
        result = subprocess.check_output([exe], input=data)
        entry = Path(tmp) / "streams"
        entry.write_bytes(result)
        os.replace(entry, path)
    print("Noto trainer cache miss", key)
    return result


def classes(values):
    labels = {}
    return [labels.setdefault(v, i) for i, v in enumerate(values)]


def build(faces, out, cache):
    descriptors = b"".join(metadata(name) + pack("III", spans) + pack("IIIHxxI", groups)
                           for name, _, _, groups, spans in faces)
    assert hashlib.sha256(descriptors).hexdigest() == "285e24d553104cd75ba506af30d05cfe2f7203b535c06d3ad8c442f6ea425fac"
    (out/"metadata").write_bytes(descriptors)
    pairs = sorted({row[3:5] for _, _, glyphs, _, _ in faces for row in glyphs})
    assert len(pairs) == 674
    source = bytearray()
    frozen = bytearray()
    for _, bitmap, glyphs, groups, _ in faces:
        tight = list(pictures(bitmap, glyphs, groups))
        assert len(tight) == len(glyphs)
        for row, pic in zip(glyphs, tight):
            frozen.extend(struct.pack("<BBHhhHxxI", *row))
            frozen.extend(pic)
            if groups:
                source.extend(row[:2])
                source.extend(pic)
    assert hashlib.sha256(frozen).hexdigest() == FROZEN, "original descriptors or pictures changed"
    (out/"oracle").write_bytes(frozen)
    encoded = train(cache, source)
    pos = 6912
    planes = bytearray(pack("bb", pairs) + encoded[:pos])
    totals = [0, 0]
    empty = longest = 0
    for _, bitmap, glyphs, groups, _ in faces:
        words = []
        for w, h, advance, x, y, *_ in glyphs:
            assert w < 64 and h < 64 and advance < 1024
            words.append((w | h << 6 | advance << 12 | pairs.index((x, y)) << 22,))
        planes.extend(struct.pack("<I", len(words)))
        planes.extend(pack("I", words))
        if groups:
            payload = bytearray()
            lengths = bytearray()
            anchors = []
            for i in range(len(words)):
                if i % 16 == 0:
                    anchors.append((len(payload),))
                length = encoded[pos]
                lengths.append(length)
                payload.extend(encoded[pos+1:pos+1+length])
                pos += length + 1
            empty += lengths.count(0)
            longest = max(longest, max(lengths))
            planes.extend(pack("H", anchors))
            planes.extend(lengths)
        else:
            raw = list(pictures(bitmap, glyphs, groups))
            payload, starts = unique(raw)
            assert classes(starts) == classes([g[-1] for g in glyphs])
            assert starts[-1]+len(raw[-1]) == len(payload)
            planes.extend(pack("H", [(i,) for i in starts]))
        totals[bool(groups)] += len(payload)
        planes.extend(struct.pack("<H", len(payload)))
        planes.extend(payload)
    assert (empty, longest) == (512, 96), (empty, longest)
    assert pos == len(encoded) and totals == [150283, 422449], (pos, len(encoded), totals)
    (out/"planes").write_bytes(planes)
    print("Ubuntu and Noto payloads", totals, "model", 6912)
