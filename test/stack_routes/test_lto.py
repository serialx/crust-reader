"""Reject broken GCC inline, callback and library evidence."""

import unittest
from unittest.mock import patch

import linked
import lto
import overlay_rebind
import settings_rows


class NativeProof(unittest.TestCase):
    def test_overlay_table_requires_one_binding_and_an_unmodified_fourth_argument(self):
        callee = "<xp_ffi::app::epub::EpubSession>::render_overlay_to"
        block = f"""422893ee: 3c5526b7 lui a3,0x3c552
422893f2: 00068693 mv a3,a3
422893f6: 0030 addi a2,sp,8
422893f8: 2085 jal 42289458 <{callee}>"""
        annotated = block.replace("00068693 mv a3,a3", "02868693 addi a3,a3,40 # 3c552028 <table>")
        self.assertEqual(overlay_rebind.overlay_callback_address(block, callee), 0x3C552000)
        far = block.replace("2085 jal 42289458", "00100097 auipc ra,0x100\n422893fc: ffc080e7 jalr -4(ra) # 423893f4")
        self.assertEqual(overlay_rebind.overlay_callback_address(far, callee), 0x3C552000)
        for old, new in (("auipc ra", "auipc t1"), ("-4(ra)", "-4(t1)"), ("jalr", "jr"), (callee, "other")):
            with self.subTest(old=old), self.assertRaises(AssertionError):
                overlay_rebind.overlay_callback_address(far.replace(old, new), callee)
        self.assertEqual(overlay_rebind.overlay_callback_address(annotated, callee), 0x3C552028)
        for old, new in (("3c5526b7", "3c5516b7"), ("00068693", "00168693"), ("3f2:", "3f4:"),
                         ("a2,sp", "a3,sp"), ("jal ", "j "), (callee, "other")):
            with self.subTest(old=old), self.assertRaises(AssertionError):
                overlay_rebind.overlay_callback_address(block.replace(old, new), callee)
        with self.assertRaises(AssertionError):
            overlay_rebind.overlay_callback_address(block + "\n" + annotated, callee)

    def test_aligned_png_table(self):
        block = """422e1d90: 3c51d6b7 lui a3,0x3c51d
422e1d94: 00068693 mv a3,a3
422e1d98: 12c8 addi a0,sp,356
422e1d9a: 010c addi a1,sp,128
422e1d9c: 03b0 addi a2,sp,456
422e1d9e: 22cd jal 422e1f80 <xp_ffi::png::decode_rows>"""
        self.assertEqual(overlay_rebind.png_callback_address(block), 0x3C51D000)
        for old, new in (("3c51d6b7", "3c51c6b7"), ("00068693", "00168693"), ("d94:", "d96:"),
                         ("a1,sp", "a3,sp"), ("decode_rows", "other")):
            with self.assertRaises(AssertionError):
                overlay_rebind.png_callback_address(block.replace(old, new))

    def test_vector_target_and_helper(self):
        first = dict(caller="a", callee=dict(name="vector::_M_check_len(int)"))
        last = dict(caller=first["callee"]["name"], callee=dict(name="throw"))
        chain = ["a", "throw"]
        for edge in (dict(last, caller="other"), dict(last, callee=dict(name="other"))):
            with self.assertRaises(linked.ConfigError):
                linked.insert_vector_check(chain, [first, edge])
        linked.insert_vector_check(chain, [first, last])
        self.assertEqual(chain, ["a", last["caller"], "throw"])

    def test_unique_post_entry(self):
        read = {1: b"/move\0", 2: b"/move2\0"}.__getitem__
        entry = [1, 3, 32, 0]
        self.assertEqual(linked.post_action(entry, "/move", read, {32: "thunk"}), (entry, "thunk"))
        for bad in (entry[:-1], entry * 2, [1, 1, 32, 0], [2, 3, 32, 0], [1, 3, 64, 0]):
            with self.assertRaises(linked.ConfigError):
                linked.post_action(bad, "/move", read, {32: "thunk"})

    def test_callback_slot_requires_signature_and_table_extent(self):
        name = "CLIPPING_PHYSICAL::{lambda(void*)#3}::_FUN(CLIPPING_PHYSICAL)"
        symbols = "10000000 00000028 r CLIPPING_PHYSICAL"
        with patch.object(lto, "_elf_words", return_value=[16]) as read:
            self.assertEqual(lto.callback_slot(b"", symbols, {16: name}, name), name)
            read.assert_called_once_with(b"", 0x10000008, 1)
            with self.assertRaises(linked.ConfigError):
                lto.callback_slot(b"", symbols, {16: name.replace("void*", "int")}, name)
            with self.assertRaises(linked.ConfigError):
                lto.callback_slot(b"", symbols.replace("28", "08"), {16: name}, name)

    def test_inline_witness_is_ordered(self):
        self.assertTrue(lto.inline_trace(["outer", "inner"], ["inner", "outer", "host"]))
        for trace in (["inner"], ["outer", "inner"], ["unrelated", "outer"]):
            self.assertFalse(lto.inline_trace(["outer", "inner"], trace))

    def test_touch_probe_must_only_return_zero(self):
        body = "a <probe>:\na: 4501 li a0,0\nc: 8082 ret"
        self.assertTrue(lto.constant_false(body))
        for bad in (body.replace("a0,0", "a0,1"), body.replace("ret", "jr a5"), body + "\ne: 8082 ret"):
            self.assertFalse(lto.constant_false(bad))

    def test_allocation_helper_fails_closed(self):
        class Image:
            blocks = {"rows": "", "std::helper": ""}
            children = {"rows": ["std::helper"], "std::helper": [settings_rows.NEW]}
            outgoing = children.__getitem__

            def edge(self, a, b):
                assert b in self.children[a]

        image = Image()
        self.assertEqual(list(settings_rows.allocation_paths(image, "rows")),
                         [("rows", "std::helper", settings_rows.NEW)])
        for target in ("std::helper", "unknown"):
            image.children["std::helper"] = [target]
            with self.assertRaises(AssertionError):
                list(settings_rows.allocation_paths(image, "rows"))
        image.blocks["std::helper"] = "jalr a5"
        image.children["std::helper"] = [settings_rows.NEW]
        with self.assertRaises(AssertionError):
            list(settings_rows.allocation_paths(image, "rows"))
