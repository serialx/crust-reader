"""Check the historical native dispatch matcher on synthetic source sites."""

import struct
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import settings_rows as rows

TABLE = "ActivityManager::begin(XpAppRuntime const&)::legacy"
SPLIT = """1000 <caller>:
1000: 511c lw a5,32(a0)
1002: 4581 li a1,0
1003: 9002 jalr t0,8(t0) # 2000 <OUTLINED_FUNCTION_1>
1004: 8782 jr a5
1006: 5110 lw a2,32(a0)
1008: 8522 mv a0,s0
100a: 9602 jalr a2
100c: 9782 jalr a5"""
SITES = {"1000": "TextClosed", "1004": "TextClosed", "1006": "Legacy", "100a": "Legacy"}


class Delivery(unittest.TestCase):
    def test_aligned_handler_accepts_only_the_matching_target(self):
        high = "1000: 420e89b7 lui s3,0x420e8"
        move = "1004: 00098993 mv s3,s3"
        load = "1004: 00098993 addi s3,s3,0 # 420e8000 <callback>"

        def bind(low):
            image = SimpleNamespace(blocks={"owner": high + "\n" + low, "callback": "420e8000 <callback>:"})
            return rows.handler_initializer(image, "owner", "callback")

        self.assertEqual(bind(move), [high, move])
        self.assertEqual(bind(load), [high, load])
        for old, new in (("420e8000", "420e9000"), ("callback", "other"), ("s3,s3", "s3,s4"),
                         ("00098993", "00198993"), ("1004", "1008"), (",0 #", ",1 #")):
            with self.subTest(change=new), self.assertRaises(AssertionError):
                bind(load.replace(old, new))

    def test_aligned_handler_requires_exact_load(self):
        high = "1000: 420e89b7 lui s3,0x420e8"
        low = "1004: 00098993 mv s3,s3"

        def bind(lines):
            image = SimpleNamespace(blocks={"owner": lines, "callback": "420e8000 <callback>:"})
            return rows.handler_initializer(image, "owner", "callback")

        pair = high + "\n" + low
        self.assertEqual(bind(pair), [high, low])
        for bad in ("420e89b7", "00098993", "1004", "s3,s3", "0x420e8"):
            with self.subTest(bad=bad), self.assertRaises(AssertionError):
                bind(pair.replace(bad, bad[:-1] + "1"))
        with self.assertRaises(AssertionError):
            bind(pair + "\n" + pair)

    def bind(self, block, sites=SITES, target=0x1234, restored="s0"):
        image = SimpleNamespace(
            objects={TABLE: (0x4000, 56)}, address={0x1234: "deliver", 0x4321: "different"},
            bytes_at=lambda addr, size: {(0x4020, 4): struct.pack("<I", target)}[addr, size],
            blocks={"caller": block, "OUTLINED_FUNCTION_1":
                    f"2000 <OUTLINED_FUNCTION_1>:\n2000: 4000 lw {restored},0(sp)\n2002: 8282 jr t0"},
            proof={}, addr2line="tool-addr2line", elf="firmware.elf",
        )
        lines = {"TextClosed": 1396, "Legacy": 1477}  # Frozen 3b84426ea sites.

        def locate(args, text):
            self.assertEqual(args[:3], ["tool-addr2line", "-e", image.elf])
            return "\n".join(f"./crates/xp-ffi/src/app/mod.rs:{lines.get(sites.get(pc), 0)}"
                             for pc in args[3:])

        with patch.object(rows.inline_sites.subprocess, "check_output", locate), patch.object(
            rows, "delivery_lines", return_value={v: k for k, v in lines.items()}
        ):
            rows.bind_delivery(image, "caller", "deliver")
        return "\n".join(image.proof["caller", "deliver"])

    def test_shared_dispatch(self):
        proof = self.bind(SPLIT.split("1006:")[0])
        self.assertIn("1004: 8782 jr a5", proof)
        self.assertIn("legacy+32 = 0x1234", proof)

    def test_shared_unlabelled_transfer(self):
        block = """1000 <caller>:
1000: 5110 lw a2,32(a0)
1002: 4581 li a1,0
1004: 9602 jalr a2
1006: 5110 lw a2,32(a0)
1008: 8522 mv a0,s0
100a: bd55 j 1004 <caller+0x4>"""
        sites = {"1000": "TextClosed", "1006": "Legacy"}
        proof = self.bind(block, sites)
        self.assertIn("100a: bd55 j 1004", proof)
        self.assertEqual(proof.count("1004: 9602 jalr a2"), 2)
        for old, new in (("j 1004", "j 1002"), ("jalr a2", "jalr a3"), ("mv a0", "mv a2"),
                         ("j 1004", "jalr a2"), ("li a1", "li a2")):
            with self.subTest(new=new), self.assertRaises((AssertionError, ValueError)):
                self.bind(block.replace(old, new), sites)

    def test_split_dispatch(self):
        proof = self.bind(SPLIT)
        for token in ("TextClosed at", "Legacy at", "1000:", "1004:", "1006:", "100a:"):
            self.assertIn(token, proof)
        self.assertNotIn("100c:", proof)

    def test_outlined_epilogue(self):
        for op in ("jal t0,", "jalr t0,-8(t0) # "):
            block = SPLIT.replace("jalr t0,8(t0) # ", op)
            self.assertIn(op + "2000 <OUTLINED_FUNCTION_1>", self.bind(block))
            with self.assertRaises(AssertionError):
                self.bind(block, restored="a5")
        with self.assertRaises(AssertionError):
            self.bind(SPLIT.replace("8(t0)", "8(t1)"))

    def test_reject_missing_load_or_jump_and_wrong_register(self):
        for site in SITES:
            with self.subTest(site=site), self.assertRaises(AssertionError):
                self.bind("\n".join(line for line in SPLIT.splitlines() if not line.startswith(site + ":")))
        for original, changed in (("jalr a2", "jalr a5"), ("jr a5", "jr a3"),
                                  ("mv a0,s0", "mv a2,s0"), ("a2,32", "a2,28")):
            with self.subTest(changed=changed), self.assertRaises(AssertionError):
                self.bind(SPLIT.replace(original, changed))

        with self.assertRaises(AssertionError):
            self.bind(SPLIT, restored="a5")

    def test_reject_crossed_sources_or_wrong_table_target(self):
        with self.assertRaises(AssertionError):
            self.bind(SPLIT, {**SITES, "1004": "Legacy", "100a": "TextClosed"})
        with self.assertRaises(AssertionError):
            self.bind(SPLIT, target=0x4321)
