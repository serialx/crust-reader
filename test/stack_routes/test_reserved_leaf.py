"""The retired QR callback keeps its ABI position and must have a null address."""

import tempfile
import unittest
from pathlib import Path

import linked


class LeafTable(unittest.TestCase):
    def test_reserved_qr(self):
        with tempfile.TemporaryDirectory() as tmp:
            self.build_path = root = Path(tmp)
            header = root / "offsets.h"
            header.write_text("LEAF(draw, 0);\nLEAF(child_qr_encode, 1);\n")
            self.raw = {
                "linked.leaf_header": header.name,
                "linked.leaf_macro": "LEAF",
                "linked.reserved_fields": {1: "child_qr_encode"},
            }.get
            frame = dict(name="draw", address="0x10", fixed_frame=16, method="direct")
            linked.save_json(root / "inspection.json", dict(frames=[frame], elf_sha256="test"))

            def read(*addresses):
                table = dict(address="0x20", size=8, leaf_addresses=addresses)
                linked.save_json(root / "table-placement.json", dict(table=table))
                return linked.map_leaves(self, root, 2)

            self.assertTrue(read("0x10", "0x0")[1]["reserved"])
            with self.assertRaisesRegex(linked.ConfigError, "invalid reserved slot"):
                read("0x10", "0x10")
            with self.assertRaisesRegex(linked.ConfigError, "not a selected frame"):
                read("0x0", "0x0")
            header.write_text("LEAF(draw, 0);\nLEAF(other, 1);\n")
            with self.assertRaisesRegex(linked.ConfigError, "invalid reserved slot"):
                read("0x10", "0x0")
