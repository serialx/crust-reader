"""Check preview BINs against the published application, without a serial port.

ESP-IDF components/bootloader_support/src/esp_image_format.c:385-415,
425-545,587-717,794-814,852-912,996-1036 and bootloader_utility.c:811-894.
This checks structure, mapping and integrity. It cannot inspect installed
eFuses, bootloader build options or the bootloader's live stack.
"""
import argparse
from dataclasses import dataclass
import hashlib
import json
from pathlib import Path
import re
import struct
import subprocess

from profiles import BOARDS

SLOT = Path.home() / "pio-slots/slot-hybrid"
ROOT = Path(__file__).resolve().parent
PAGE = 65536
# soc/{esp32s3,esp32c61}/include/soc/soc.h, SOC_*_LOW / SOC_*_HIGH.
IROM = (0x42000000, 0x44000000)
DROM = (0x3C000000, 0x3E000000)
RAM = {
    "esp32s3": [(0x40370000, 0x403E0000), (0x3FC88000, 0x3FD00000),
                (0x50000000, 0x50002000), (0x600FE000, 0x60100000)],
    "esp32c61": [(0x40800000, 0x40850000)],
}


def require(ok, message):
    if not ok:
        raise ValueError(message)


@dataclass(frozen=True)
class Segment:
    offset: int
    address: int
    size: int

    def within(self, bounds):
        low, high = bounds
        return low <= self.address and self.address + self.size <= high

    def pages(self, base):
        start = self.address - base
        return range(start // PAGE, (start + self.size + PAGE - 1) // PAGE)

    def ram_start(self, chip):
        # esp32s3/include/soc/soc.h:193-198. IRAM above 0x40378000
        # shares its SRAM with DRAM starting at 0x3fc88000. The low
        # part of an IRAM segment can straddle that boundary.
        if chip == "esp32s3" and self.within(RAM[chip][0]):
            return self.address - (0x40378000 - 0x3FC88000)
        return self.address


def mappings(chip, segments, entry):
    data = IROM if chip == "esp32c61" else DROM
    require(segments[0].within(data) and segments[0].size >= 256, "descriptor outside DROM")
    flash = []
    ram = []
    for s in segments:
        require(s.size % 4 == 0 and s.size < 0x1000000, "segment length")
        if s.within(data) or s.within(IROM):
            require(s.address % PAGE == s.offset % PAGE, "unaligned flash mapping")
            flash.append(s)
        elif s.address != 0:  # esptool padding
            require(any(s.within(bounds) for bounds in RAM[chip]), "RAM range")
            start = s.ram_start(chip)
            require(all(start + s.size <= lo or hi <= start for lo, hi in ram),
                    "overlapping RAM segments")
            ram.append((start, start + s.size))
    require(len(flash) == 2 and flash[1].within(IROM), "expected DROM then IROM")
    # S3 aliases the two windows. C61 has just one. A shared page at different
    # file offsets loses the end of the first segment on the second mapping.
    require(set(flash[0].pages(data[0])).isdisjoint(flash[1].pages(IROM[0])), "overlapping flash pages")
    require(any(s.address <= entry < s.address + s.size
                for s in segments if s.within(IROM) or s.within(RAM[chip][0])),
            "entry outside executable segments")


def check(profile, image):
    board = BOARDS[profile]
    chip = board.chip
    require(288 <= len(image) <= board.ceiling, "release ceiling or truncated image")
    magic, count, mode, freq_size, entry, wp, pads, kind, legacy, low, high, reserved, digest = (
        struct.unpack_from("<BBBBIB3sHBHH4sB", image))
    require(magic == 0xE9 and 1 <= count <= 16, "magic or segment count")
    require(kind == (9 if chip == "esp32s3" else 20), "chip ID")
    require((mode, freq_size, wp, pads) == (2, 0x4F, 0xEE, bytes(3)), "flash bus")
    require((legacy, low, high, reserved, digest) == (0, 0, 65535, bytes(4), 1), "revision or flags")
    # esp_app_desc_t starts immediately after the first segment header.
    require(image[32:48] == bytes.fromhex("3254cdab") + bytes(12), "application magic or secure version")
    require(image[208:213] == struct.pack("<HHB", 0, 199, 16), "eFuse revision or MMU page size")
    require(image[213:288] == bytes(75), "reserved application fields")
    marker = f"CROSSPOINT-BOARD-V1:{profile};".encode()
    # The streaming checker can also contain the bare prefix as a constant.
    require(re.findall(rb"CROSSPOINT-BOARD-V1:[!-:<-~]{1,23};", image) == [marker],
            "update board identifier")
    pos = 24
    segments = []
    checksum = 0xEF
    for _ in range(count):
        require(pos + 8 <= len(image), "missing segment header")
        address, length = struct.unpack_from("<II", image, pos)
        pos += 8
        require(pos + length <= len(image), "truncated segment")
        segments.append(Segment(pos, address, length))
        for byte in memoryview(image)[pos:pos + length]:
            checksum ^= byte
        pos += length
    mappings(chip, segments, entry)
    end = (pos // 16 + 1) * 16
    require(end + 32 == len(image), "image footer size")
    require(checksum == image[end - 1], "checksum")
    require(hashlib.sha256(image[:end]).digest() == image[end:], "validation hash")
    return segments


def compare(profile, ref, candidate, elf):
    before = check(profile, ref)
    after = check(profile, candidate)
    # Every header byte except segment count and entry, checked above.
    for start, end in [(0, 1), (2, 4), (8, 24), (32, 112), (208, 288)]:
        require(ref[start:end] == candidate[start:end], f"header mismatch at {start:#x}..{end:#x}")
    # Time, date, IDF compatibility string and ELF digest identify this build.
    require(candidate[176:208] == hashlib.sha256(elf).digest(), "ELF digest")
    return {"profile": profile, "published": len(ref), "candidate": len(candidate),
            "ceiling": BOARDS[profile].ceiling, "published_segments": len(before),
            "candidate_segments": len(after),
            "published_header": ref[:24].hex(), "candidate_header": candidate[:24].hex(),
            "sha256": hashlib.sha256(candidate).hexdigest()}


def describe(chip, path):
    result = subprocess.run([SLOT / "penv/bin/python3", SLOT / "packages/tool-esptoolpy/esptool.py",
                             "--chip", chip, "image-info", path], capture_output=True, text=True, check=True)
    require(result.stdout.count("(valid)") == 2, "esptool checksum or hash")
    require("Application Information" in result.stdout, "esptool did not find app descriptor")
    return result.stdout


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--published", type=Path, required=True)
    parser.add_argument("--built", type=Path, default=ROOT / "target")
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("profiles", nargs="*")
    args = parser.parse_args()
    args.out.mkdir(exist_ok=True, parents=True)
    for name in args.profiles or BOARDS:
        board = BOARDS[name]
        ref = args.published / f"crust-2.1.0-crust.11-{name}.bin"
        image = args.built / name / "firmware.bin"
        if not image.exists():
            image = args.built / f"{name}.bin"
        for label, path in [("published", ref), ("candidate", image)]:
            (args.out / f"{name}-{label}.txt").write_text(describe(board.chip, path))
        summary = compare(name, ref.read_bytes(), image.read_bytes(), image.with_suffix(".elf").read_bytes())
        print(json.dumps(summary))


if __name__ == "__main__":
    main()
