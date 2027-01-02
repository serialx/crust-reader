"""Negative tests for app-only image checks. No bootloader, card or board needed."""
import hashlib
import struct
import unittest

from check_images import ROOT, Segment, check, compare, installed, mappings, payload, product_settings


def image():
    prefix = bytearray.fromhex("e902024f20000142ee0000001400000000ffff0000000001")
    prefix += struct.pack("<II", 0x42000020, 320)
    prefix += bytes(320)
    prefix[32:36] = bytes.fromhex("3254cdab")
    prefix[176:208] = hashlib.sha256(b"elf").digest()
    prefix[208:213] = struct.pack("<HHB", 0, 199, 16)
    board = b"CROSSPOINT-BOARD-V1:onepage;"
    prefix[288:288 + len(board)] = board
    prefix[4:8] = struct.pack("<I", 0x42010000 + len(prefix) + 8)
    prefix += struct.pack("<II", 0x42010000 + len(prefix) + 8, 4)
    prefix += bytes(4)
    checksum = 0xEF
    for byte in prefix[32:352]:
        checksum ^= byte
    prefix += bytes(15 - len(prefix) % 16) + bytes([checksum])
    return prefix + hashlib.sha256(prefix).digest()


class Images(unittest.TestCase):
    def test_split_ram_section_requires_every_byte_even_when_zero(self):
        address = 0x3fc88000
        first = Segment(4, address, 4)
        second = Segment(12, address + 4, 4)
        data = b"....DATA....\x00END"
        payload(data, [second, first], address + 2, b"TA\x00END")
        with self.assertRaisesRegex(ValueError, "payload differs"):
            payload(data, [first, second], address, b"DATA\x00BAD")
        with self.assertRaisesRegex(ValueError, "unloaded"):
            payload(data, [first, Segment(13, address + 5, 3)], address, b"DATA\x00END")

    def test_xtensa_reservations_are_not_loadable(self):
        desc = Segment(32, 0x3C000020, 256)
        code = Segment(0x10020, 0x42010020, 256)
        vectors = Segment(0x10128, 0x40374000, 0x4400)
        data = Segment(0x14530, 0x3FC88400, 64)
        mappings("esp32s3", [desc, code, vectors, data], vectors.address)
        with self.assertRaisesRegex(ValueError, "overlapping RAM"):
            mappings("esp32s3", [desc, code, vectors, Segment(0x14530, 0x3FC88000, 64)],
                     vectors.address)
        with self.assertRaisesRegex(ValueError, "overlapping flash"):
            mappings("esp32s3", [desc, Segment(0x10020, 0x42000020, 256), vectors],
                     vectors.address)

    def test_xtensa_partial_data_page_stays_reserved(self):
        # Sticky's unwind header put the last 192 bytes of data on page 30.
        data = Segment(0x20, 0x3C000020, 0x1E00A0)
        vectors = Segment(0x510020, 0x40378000, 0x400)
        code = Segment(0x1F0020, 0x421F0020, 0x320000)
        mappings("esp32s3", [data, code, vectors], vectors.address)
        early = Segment(code.offset, 0x421E0020, code.size)
        with self.assertRaisesRegex(ValueError, "overlapping flash"):
            mappings("esp32s3", [data, early, vectors], vectors.address)

    def test_installed_slots_and_drive_name(self):
        dual = (ROOT.parent / "partitions.csv").read_text()
        vendor = (ROOT.parent / "partitions_picco.csv").read_text()
        self.assertEqual(installed("onepage", dual), 0x640000)
        self.assertEqual(installed("picco", vendor), 0xE70000)
        for bad in [dual, vendor.replace("safeboot", "app1"), vendor.replace("0xC000,", "0xB000,")]:
            with self.assertRaisesRegex(ValueError, "partition"):
                installed("picco", bad)
        label = b"CrossPoint_X4_Pro"
        self.assertEqual(product_settings("x4pro", label, label), "partitions.csv")
        with self.assertRaisesRegex(ValueError, "USB_PRODUCT"):
            product_settings("x4pro", label, b"CrossPoint_X4_Classic")

    def test_disjoint_pages(self):
        # Both segment offsets can satisfy the modulo rule even when
        # a later MMU mapping would replace part of an earlier one.
        mappings("esp32c61", [Segment(32, 0x42000020, 256),
                               Segment(0x20500, 0x42010500, 100)], 0x42010500)
        with self.assertRaisesRegex(ValueError, "overlapping flash"):
            mappings("esp32c61", [Segment(32, 0x42000020, 256),
                                   Segment(0x20500, 0x42000500, 100)], 0x42000500)

    def test_header_integrity_and_descriptor(self):
        good = image()
        compare("onepage", good, good, b"elf")
        for offset, why in [(0, "magic"), (12, "chip"), (210, "eFuse"), (24, "mapping"),
                            (290, "board identifier"), (-33, "checksum"), (-1, "hash")]:
            bad = bytearray(good)
            bad[offset] ^= 1
            with self.assertRaisesRegex(ValueError, why):
                check("onepage", bad)
        double = bytearray(good)
        other = b"CROSSPOINT-BOARD-V1:x4;"
        double[320:320 + len(other)] = other
        with self.assertRaisesRegex(ValueError, "board identifier"):
            check("onepage", double)
        with self.assertRaisesRegex(ValueError, "ELF digest"):
            compare("onepage", good, good, b"another build")


if __name__ == "__main__":
    unittest.main()
