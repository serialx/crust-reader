"""Restore the public FAT seed, and check the mounted volume independently of SdFat."""
from pathlib import Path
import hashlib
import struct
import sys
import zlib

from recording_root import ROOT

HERE = Path(__file__).resolve().parent
CASE = HERE / "x3-o0-d0-boot"
sys.path.insert(0, str(ROOT / "test/ui_screens"))
from lane_kit.B.E.fat35 import image_files

SETTINGS = "/.crosspoint/settings.json"
PIECE = 1024 * 1024


def compare_images(image, final):
    """Compare all bytes, including unused sectors and unwritten regions."""
    offset = 0
    first = None
    with image.open("rb") as work, final.open("rb") as reference:
        while True:
            left, right = work.read(PIECE), reference.read(PIECE)
            if len(left) != len(right):
                raise ValueError(f"{image} and {final} differ in size: "
                                 f"{image.stat().st_size} and {final.stat().st_size} bytes")
            if not left:
                break
            if left != right and first is None:
                first = offset + next(i for i, (a, b) in enumerate(zip(left, right)) if a != b)
            offset += len(left)
    if first is not None:
        raise ValueError(f"{image} and {final} differ at offset {first} (byte {first + 1})")


def inventory(image):
    return {name: data for name, data, _ in image_files(image)}


def restore(path, mode):
    raw = zlib.decompress((CASE / "seed.z").read_bytes())
    size, = struct.unpack_from("<Q", raw)
    with path.open("wb") as image:
        image.truncate(size)
        for sector, contents in struct.iter_unpack("<I512s", raw[8:]):
            if sector >= size // 512:
                raise ValueError("seed sector outside image")
            image.seek(sector * 512)
            image.write(contents)

    # Read this case's one-partition FAT32 BPB. Mutate fixtures only before mount.
    with path.open("r+b") as image:
        def read(offset, length):
            image.seek(offset)
            return image.read(length)

        def number(offset, length):
            return int.from_bytes(read(offset, length), "little")

        start = 512 * number(454, 4)
        spc = number(start + 13, 1)
        reserved = number(start + 14, 2)
        copies = number(start + 16, 1)
        sectors = number(start + 36, 4)
        clusters = (number(start + 32, 4) - reserved - copies * sectors) // spc
        fat = start + reserved * 512
        entries = bytearray(read(fat, sectors * 512))
        # This seed has one LFN and one short entry per visible name.
        root = fat + copies * sectors * 512
        folder = root + spc * 512
        stamps = {}
        for name, offset in [("/.crosspoint", root + 64),
                             (SETTINGS, folder + 96), ("/.crosspoint/state.json", folder + 160)]:
            stamps[name] = struct.unpack("<HH", read(offset + 22, 4))
        if mode == "missing":
            # The captured LFN, short entry and data cluster of settings.json.
            pos = folder + 64
            if read(pos + 32, 11) != b"SETTIN~1JSO" or number(pos + 58, 2) != 4:
                raise ValueError("settings seed layout changed")
            for offset in [pos, pos + 32]:
                image.seek(offset)
                image.write(b"\xe5")
            struct.pack_into("<I", entries, 16, 0)

        free = 0
        for cluster in range(2, clusters + 2):
            if not struct.unpack_from("<I", entries, 4 * cluster)[0] & 0x0fffffff:
                if mode == "full":
                    # No free clusters. Mark unused space unavailable without
                    # introducing a new visible file or allocating 2 GiB.
                    struct.pack_into("<I", entries, 4 * cluster, 0x0ffffff7)
                else:
                    free += 1
        if mode in ("missing", "full"):
            for i in range(copies):
                image.seek(fat + i * sectors * 512)
                image.write(entries)
            image.seek(start + number(start + 48, 2) * 512 + 488)
            image.write(struct.pack("<I", free))
    return inventory(path), free, stamps


def check(path, mode, before, free, stamps, trace):
    if f"free clusters {free}" not in trace.splitlines():
        raise ValueError("free space differs from FAT")
    rows = [line.split() for line in trace.splitlines() if line.startswith("entry ")]
    if [row[1] for row in rows] != ["/.crosspoint", *before]:
        raise ValueError("directory order differs from seed")
    for _, name, length, date, time in rows:
        if int(length) != len(before.get(name, b"")) or (int(time), int(date)) != stamps[name]:
            raise ValueError(f"wrong seed attributes for {name}")
    if ("mkdir existing 0" in trace) != (mode != "missing"):
        raise ValueError("mkdir of existing folder")
    if ("card refused sector write" in trace) != (mode == "refuse"):
        raise ValueError("sector refusal")
    expected = before.copy()
    if mode in ("boot", "held"):
        expected[SETTINGS] = (CASE / "settings.json").read_bytes()
    if inventory(path) != expected:
        raise ValueError(f"unexpected final card files for {mode}")
    if ("Failed to resave" in trace) != (mode in ("refuse", "full")):
        raise ValueError(f"wrong write result for {mode}")
    if ("settings defaults" in trace) != (mode == "missing"):
        raise ValueError(f"wrong settings source for {mode}")


def sectors(path):
    expected = (CASE / "card.sha256").read_text().strip()

    def digest():
        with path.open("rb") as image:
            return hashlib.file_digest(image, "sha256").hexdigest()

    if path.stat().st_size != 4198400 * 512 or digest() != expected:
        raise ValueError("final card differs")
    # A change outside the live files must be detected too.
    with path.open("r+b") as image:
        image.seek(-1, 2)
        last = image.read(1)
        image.seek(-1, 2)
        image.write(bytes([last[0] ^ 1]))
        image.flush()
        try:
            if digest() == expected:
                raise ValueError("accepted changed card sector")
        finally:
            image.seek(-1, 2)
            image.write(last)
    print("all 4,198,400 card sectors matched, changed final sector rejected")
