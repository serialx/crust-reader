"""Restore the public FAT seed, and check the mounted volume independently of SdFat."""
from pathlib import Path
import struct
import sys
import zlib

HERE = Path(__file__).resolve().parent
CASE = HERE / "x3-o0-d0-boot"
sys.path.insert(0, str(HERE.parents[2] / "test/ui_screens"))
from lane_kit.B.E.fat35 import image_files

SETTINGS = "/.crosspoint/settings.json"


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
        if mode == "missing":
            # The captured LFN, short entry and data cluster of settings.json.
            pos = fat + (copies * sectors + spc) * 512 + 64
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
    return inventory(path), free


def check(path, mode, before, free, trace):
    if f"free clusters {free}" not in trace.splitlines():
        raise ValueError("free space differs from FAT")
    rows = [line.split() for line in trace.splitlines() if line.startswith("entry ")]
    if [row[1] for row in rows] != ["/.crosspoint", *before]:
        raise ValueError("directory order differs from seed")
    for _, name, length, date, time in rows[1:]:
        if (int(length), int(date), int(time)) != (len(before[name]), 0x5821, 0):
            raise ValueError(f"wrong seed attributes for {name}")
    expected = before.copy()
    if mode in ("boot", "held"):
        expected[SETTINGS] = (CASE / "settings.json").read_bytes()
    if inventory(path) != expected:
        raise ValueError(f"unexpected final card files for {mode}")
    if ("Failed to resave" in trace) != (mode in ("refuse", "full")):
        raise ValueError(f"wrong write result for {mode}")
    if ("settings defaults" in trace) != (mode == "missing"):
        raise ValueError(f"wrong settings source for {mode}")
