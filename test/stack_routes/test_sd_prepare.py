"""SD preparation must retain each physical service dispatch."""

import unittest

from current import sd_free_helper
from overlay_rebind import sd_callbacks


class SdProof(unittest.TestCase):
    def test_outlined_free_initializer(self):
        clear = "xp_ffi::font_sd::clear"
        helper = "<xp_core::sdfont::pool::Cache>::clear_overflow"
        init = "addi a1,a1,4 # 123 <xp_native_sd_free>\nsw a1,60(sp)"

        def resolve(call):
            blocks = {
                clear: f"{call}\naddi a1,sp,40\njal 100 <{helper}>",
                helper: "lw a2,20(s4)\njalr a2",
                "OUTLINED_FUNCTION_193": init,
                "other": init,
            }
            return sd_free_helper("sd-pool-0-free", blocks)

        target = "4233fa74 <OUTLINED_FUNCTION_193>"
        for op in ("jal t0,", "jalr t0,-12(t0) # ", "jalr t0,8(t0) # ", "jalr t0,t0 # "):
            with self.subTest(op=op):
                self.assertEqual(resolve(op + target), helper)
        for call in ("jalr t0,8(t1) # " + target, "jalr ra,8(t0) # " + target,
                     "jalr t0,8(t0) # 4233fa74 <other>"):
            with self.subTest(call=call), self.assertRaises(AssertionError):
                resolve(call)

    def test_fetch_site_and_inline_chain(self):
        methods = ["File>::open", "File>::read_sequential::<xp_core::font::raw::Glyph>", "Services>::log"]
        trace = "".join(
            f"0x{pc}\n<xp_core::sdfont::pool::{method}\npool.rs:1\nfetch\npool.rs:2\nprepare\nfont_sd.rs:3\n"
            for pc, method in enumerate(methods)
        )
        sites = ["0", "1", "2"]
        self.assertEqual(len(sd_callbacks(trace, sites, "prepare", "fetch")), 3)
        for wrong in ("0x1", "open", "fetch", "prepare", "Glyph"):
            with self.assertRaises(AssertionError):
                sd_callbacks(trace.replace(wrong, "other"), sites, "prepare", "fetch")

    def test_free_slot_and_register(self):
        clear = "xp_ffi::font_sd::clear"
        for tag, fn, load in (
            ("pool-0", "Cache>::clear_overflow", "lw a2,20(s4)"),
            ("pool-1", "Cache>::clear_advances", "lw a2,20(s3)"),
            ("pool-2", "Resident>::free_mini", "mv a2,a1"),
            ("ligatures", "Resident>::free_ligatures", "mv a2,a1"),
        ):
            helper = "<xp_core::sdfont::pool::" + fn
            label = f"sd-{tag}-free"
            init = "addi a1,a1,4 # 123 <xp_native_sd_free>\nsw a1,60(sp)\naddi a1,sp,40\n"
            blocks = {clear: init + f"lw a1,60(sp)\njal 100 <{helper}>", helper: load + "\njalr a2"}
            self.assertEqual(sd_free_helper(label, blocks), helper)
            for wrong in ("jalr a2", "60(sp)", "xp_native_sd_free", helper, load):
                bad = {k: v.replace(wrong, "wrong") for k, v in blocks.items()}
                with self.assertRaises(AssertionError):
                    sd_free_helper(label, bad)
