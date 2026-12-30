"""Clock and feedback evidence which exact final panel bytes alone cannot prove."""
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "rust/crates/crust-sim"))
import shot_clock as clock

SITE = """10: a lw a1,20(a0)
12: b lw s0,28(a0)
14: c addi a0,sp,32
16: d jalr a1
18: e lbu s5,33(sp)
1a: f jalr s0
1c: a addi s2,sp,9
1e: b sw a0,12(sp)
"""
TAGS = {"a": "manual", "b": "shot"}
TRACE = ["N a 0", "R a 9", "N a 0", "R a 11", "N b 0", "R b 13", "S b 13"]
BMP = "/screenshots/screenshot-13.bmp"
LOG = f"""screenshot begin {BMP}
call resources.screenshot_file
call xp_native_screen_replace_pending
request 2
call runtime.delay_ms
screenshot delay 15 1015
screenshot cleanup
request 1
call xp_native_source_publish
screenshot published
"""


class Screenshot(unittest.TestCase):
    def test_unique_return(self):
        self.assertEqual(clock.screenshot_return(SITE, 20, 28), "1c")
        for text, count in (("", 0), (SITE.replace("jalr s0", "jalr t0"), 0), (SITE * 2, 2)):
            with self.assertRaisesRegex(ValueError, f"clock site, found {count}"):
                clock.screenshot_return(text, 20, 28)

    def test_independent_sample(self):
        self.assertEqual(clock.window(TRACE, TAGS, 10), [("manual", 11), ("shot", 13)])
        with self.assertRaisesRegex(ValueError, "unknown runtime caller"):
            clock.window(TRACE, {}, 10)
        for trace, reason in ((TRACE[:-1], "missing independent"),
                              (TRACE[:-1] + ["S b 12"], "sample differs"),
                              (["N a 0"] + TRACE, "ambiguous"),
                              (["R a 10"] + TRACE, "backward")):
            with self.assertRaisesRegex(ValueError, reason):
                clock.window(trace, TAGS, 10)

    def test_edges(self):
        keys = ["power true", "down true", "down false", "power false"]
        steps = [{"fw_ms": 20, "guest_ms": 30}] + [
            {"text": "hmp:qom-set /machine/x3-keys " + k, "guest_ms": t}
            for k, t in zip(keys, (41, 41, 61, 64))]
        self.assertEqual(clock.contacts(steps), {31: 96, 51: 64, 54: 0})
        with self.assertRaisesRegex(ValueError, "Power and Down"):
            clock.contacts(steps[:2] + steps[-1:])
        steps[2]["guest_ms"] = 61
        with self.assertRaisesRegex(ValueError, "interval"):
            clock.contacts(steps)

    def test_clock_order(self):
        tags = {"manual": (1, 2), "shot": (3, 4)}
        self.assertEqual(clock.replay(["manual 10", "shot 10"], tags), "1 2 10 3 4 10")
        for seq in ([], ["manual 10"], ["shot 10", "shot 10"], ["shot 10", "manual 11"],
                    ["manual 11", "shot 10"], ["other 10", "shot 13"]):
            with self.assertRaisesRegex(ValueError, "clock"):
                clock.replay(seq, tags)

    def test_feedback(self):
        clock.feedback(LOG, BMP)
        for line, reason in (("request 2", "Fast flash"), ("screenshot delay 15 1015", "delay"),
                             ("screenshot cleanup", "cleanup"), ("request 1", "Half restore"),
                             ("call xp_native_source_publish", "publication")):
            with self.assertRaisesRegex(ValueError, reason):
                clock.feedback(LOG.replace(line, ""), BMP)
        with self.assertRaisesRegex(ValueError, "999 ms"):
            clock.feedback(LOG.replace("1015", "1014"), BMP)

    def test_saved_bytes(self):
        expected = [(BMP, b"BM0", None)]
        clock.compare(LOG, expected, expected)
        for files, reason in (([], "found 0"), ([(BMP, b"BM1", None)], "bytes differ"),
                              ([(BMP.replace("13", "12"), b"BM0", None)], "path differs")):
            with self.assertRaisesRegex(ValueError, reason):
                clock.compare(LOG, expected, files)


if __name__ == "__main__":
    unittest.main()
