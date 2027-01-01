"""Check preview BINs against the published application, without a serial port.

ESP-IDF components/bootloader_support/src/esp_image_format.c:385-415,
425-545,587-717,794-814,852-912,996-1036 and bootloader_utility.c:811-894.
This checks structure, mapping and integrity. It cannot inspect installed
eFuses, bootloader build options or the bootloader's live stack.
"""
import argparse
import csv
from dataclasses import dataclass
import hashlib
import io
import json
from pathlib import Path
import re
import struct
import subprocess

from elftools.elf.constants import SH_FLAGS
from elftools.elf.elffile import ELFFile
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


def payload(image, segments, address, expected):
    # esptool may split a RAM section at a flash alignment boundary.
    # Walk the loaded ranges so a missing zero byte also fails.
    pos = address
    for segment in sorted(segments, key=lambda s: s.address):
        end = min(address + len(expected), segment.address + segment.size)
        if pos >= end or segment.address > pos:
            continue
        start = segment.offset + pos - segment.address
        require(image[start:start + end - pos] == expected[pos - address:end - address],
                f"ELF payload differs at section {address:#x}")
        pos = end
    require(pos == address + len(expected), f"unloaded ELF bytes in section {address:#x}")


def loaded_sections(profile, image, segments, elf):
    file = ELFFile(io.BytesIO(elf))
    require(file.elfclass == 32 and file.little_endian, "expected little-endian ELF32")
    machine = "EM_RISCV" if BOARDS[profile].chip == "esp32c61" else "EM_XTENSA"
    require(file["e_machine"] == machine, "ELF target")
    require(file["e_entry"] == struct.unpack_from("<I", image, 4)[0], "ELF entry")
    count = 0
    descriptor = False
    for section in file.iter_sections():
        if section["sh_type"] == "SHT_NOBITS" or not section["sh_flags"] & SH_FLAGS.SHF_ALLOC:
            continue
        if not section["sh_size"]:
            continue
        data = section.data()
        if section.name == ".flash.appdesc":
            require(len(data) == 256 and section["sh_addr"] == segments[0].address,
                    "misplaced ELF application descriptor")
            # build.py supplies --elf-sha256-offset 0xb0, relative to the BIN.
            data = data[:144] + hashlib.sha256(elf).digest() + data[176:]
            descriptor = True
        payload(image, segments, section["sh_addr"], data)
        count += 1
    require(descriptor, "missing ELF application descriptor")
    return count


def installed(profile, table):
    # flash/src/c3.rs:41-95. A default install can run from either slot.
    # Picco keeps the vendor recovery partition and only one application.
    rows = {}
    end = 0
    for row in csv.reader(table.splitlines(), skipinitialspace=True):
        if not row or row[0].startswith("#"):
            continue
        name, kind, subtype, offset, size, flags = [field.strip() for field in row]
        key = (kind, subtype)
        start, length = int(offset, 0), int(size, 0)
        require(key not in rows and not flags and end <= start, "partition overlap or flags")
        end = start + length
        require(end <= 16 * 1024 * 1024, "partition beyond flash")
        rows[key] = (name, start, length)

    expected = {
        ("data", "nvs"): ("nvs", 0x9000, 0x5000),
        ("data", "ota"): ("otadata", 0xE000, 0x2000),
        ("app", "ota_0"): ("app0", 0x10000, 0x640000),
        ("app", "ota_1"): ("app1", 0x650000, 0x640000),
        ("data", "spiffs"): ("spiffs", 0xC90000, 0x360000),
        ("data", "coredump"): ("coredump", 0xFF0000, 0x10000),
    }
    if profile == "picco":
        expected = {
            ("data", "nvs"): ("nvs", 0x9000, 0xC000),
            ("data", "ota"): ("otadata", 0x15000, 0x2000),
            ("app", "factory"): ("safeboot", 0x20000, 0xC0000),
            ("app", "ota_0"): ("app", 0xE0000, 0xE70000),
            ("data", "spiffs"): ("spiffs", 0xF50000, 0x80000),
            ("data", "coredump"): ("coredump", 0xFD0000, 0x10000),
        }
    require(rows == expected, "installed partition layout")
    return rows["app", "ota_0"][2]


def product_settings(profile, ref, candidate):
    root = ROOT.parent
    ini = (root / "platformio.ini").read_text()
    base = ini.split("[base]\n")[1].split("\n[")[0]
    section = ini.split(f"[env:{profile}]\n")[1].split("\n[")[0]
    props = dict(re.findall(r"^(board[\w.]*)\s*=\s*(\S+)", base + "\n" + section, re.M))
    table = props["board_build.partitions"]
    require(table == ("partitions_picco.csv" if profile == "picco" else "partitions.csv"),
            "partition selection")
    limit = installed(profile, (root / table).read_text())
    require(max(len(ref), len(candidate)) <= limit, "installed slot size")
    require(props["board_build.flash_mode"] == "dio" and props["board_build.flash_size"] == "16MB",
            "installed flash settings")
    if profile == "onepage":
        board = json.loads((root / "boards" / (props["board"] + ".json")).read_text())
        require(board["build"]["mcu"] == "esp32c61" and board["build"]["f_flash"] == "80000000L"
                and board["build"]["flash_mode"] == "dio" and board["upload"]["flash_size"] == "16MB",
                "OnePage flash settings")
        require("CONFIG_SPIRAM_MODE_QUAD=y" in section and "CONFIG_SPIRAM_SPEED_40M=y" in section,
                "OnePage PSRAM")
    else:
        require(props["board"] == "esp32-s3-devkitc1-n16r8", "S3 board selection")
    if "-DFREEINK_CAP_USB_MSC=1" in section:
        for key in ["USB_PRODUCT", "USB_MANUFACTURER"]:
            value = re.search(rf"-D{key}=\\\"(\w+)\\\"", section)
            require(value and all(value[1].encode() in data for data in (ref, candidate)),
                    f"missing {key} text")
    return table


def compare(profile, ref, candidate, elf):
    before = check(profile, ref)
    after = check(profile, candidate)
    # Every header byte except segment count and entry, checked above.
    for start, end in [(0, 1), (2, 4), (8, 24), (32, 112), (208, 288)]:
        require(ref[start:end] == candidate[start:end], f"header mismatch at {start:#x}..{end:#x}")
    # Time, date, IDF compatibility string and ELF digest identify this build.
    require(candidate[176:208] == hashlib.sha256(elf).digest(), "ELF digest")
    table = product_settings(profile, ref, candidate)
    return {"profile": profile, "published": len(ref), "candidate": len(candidate), "table": table,
            "ceiling": BOARDS[profile].ceiling, "published_segments": len(before),
            "candidate_segments": len(after),
            "published_header": ref[:24].hex(), "candidate_header": candidate[:24].hex(),
            "sha256": hashlib.sha256(candidate).hexdigest()}, after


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
        candidate = image.read_bytes()
        elf = image.with_suffix(".elf").read_bytes()
        summary, segments = compare(name, ref.read_bytes(), candidate, elf)
        summary["loaded_sections"] = loaded_sections(name, candidate, segments, elf)
        print(json.dumps(summary))


if __name__ == "__main__":
    main()
