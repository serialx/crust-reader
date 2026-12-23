"""The header painter's own table calls stay bound to the DrawTarget slots."""

from collections import defaultdict
import re
import unittest

import screen_stack as stack

PAINT = "header_paint::paint(x)"
CHROME = "header_paint::paintChrome(x)"
STATUS = "header_paint::statusRect(x)"
DRAW = "freeink::ui::drawText(x)"
TOUCH = "InputManager::hasTouch() const"
HAS_TOUCH = "HalGPIO::hasTouch() const"
TARGET = stack.SDK_TARGET + "::"
SLOTS = {16: "measureText(", 20: "lineHeight(", 24: "inkBounds(", 28: "fill(", 44: "text("}


def call(slot, reg="a5"):
    return f"  1: lw\ta5,0(s1)\n  2: lw\t{reg},{slot}(a5)\n  3: jalr\t{reg}\n"


def to(name):
    return f"  4: jal\t42000000 <{name}>\n"


class Image:
    def __init__(self, blocks):
        self.blocks = blocks
        self.frame = dict.fromkeys(blocks, 16)
        self.proof = {}

    def outgoing(self, n):
        return {m for m in re.findall(r"<(.+)>$", self.blocks[n], re.M) if m in self.blocks}

    def slot(self, table, slot):
        assert table == stack.SDK_TARGET
        return TARGET + SLOTS[slot], f"vptr+{slot}"

    def lines(self, n, pattern):
        return stack.Image.lines(self, n, pattern)


class HeaderPainter(unittest.TestCase):
    def setUp(self):
        self.blocks = {PAINT: to(CHROME) + to(STATUS) + call(44, "a6") + to(DRAW), CHROME: call(28) + call(16),
                       STATUS: call(20) + call(24), DRAW: call(44),
                       TOUCH: "x\n  1:\tli\ta0,0\n  2:\tret\n", HAS_TOUCH: to(TOUCH)}

    def bind(self):
        im, indirect = Image(self.blocks), defaultdict(set)
        excluded = set()

        def linked(a, b):
            assert b in im.outgoing(a), (a, b)

        stack.bind_header(im, stack.header_painter(im), linked, indirect, excluded)
        self.assertFalse(excluded)
        return {n: {t.removeprefix(TARGET) for t in targets} for n, targets in indirect.items()}

    def test_each_helper_is_bound(self):
        self.assertEqual(self.bind(), {PAINT: {"text("}, CHROME: {"fill(", "measureText("},
                                       STATUS: {"lineHeight(", "inkBounds("}, DRAW: {"text("}})

    def test_moves_and_spills_keep_their_slot(self):
        # The second load of a6 is an argument of another call.
        self.blocks[PAINT] = (to(CHROME) + to(STATUS) + "  1: lw\ta5,0(s1)\n  2: lw\ts2,44(a5)\n  3: lw\ta6,20(s6)\n"
                              "  4: mv\ta6,s2\n  5: lw\ts2,96(sp)\n  6: jr\ta6\n")
        self.blocks[CHROME] += ("  1: lw\ta5,0(s1)\n  2: lw\ta6,28(a5)\n  3: sw\ta6,8(sp)\n  4: li\ta6,1\n"
                                "  5: lw\ta6,8(sp)\n  6: jalr\ta6\n")
        found = self.bind()
        self.assertEqual(found[PAINT], {"text("})
        self.assertEqual(found[CHROME], {"fill(", "measureText("})

    def test_missing_or_unknown_call_stops_the_audit(self):
        for change in ({PAINT: to(CHROME) + call(44)},                      # no ink bounds
                       {STATUS: call(20) + "  1: jalr\ta4\n"},              # no load
                       {STATUS: call(24) + "  1: lw\ta4,20(s3)\n  2: jalr\ta4\n"},  # not a table
                       {CHROME: call(28) + call(60)},                       # no such slot
                       {CHROME: call(28) + "  1: lw\ta4,8(sp)\n  2: jalr\ta4\n"},  # no spill
                       {CHROME: call(28) + to("void freeink::ui::button<1u>(x)"),
                        "void freeink::ui::button<1u>(x)": ""}):
            with self.subTest(change=change):
                self.setUp()
                self.blocks.update(change)
                with self.assertRaises(AssertionError):
                    self.bind()

    def test_older_image_calls_the_sdk(self):
        sdk = "void freeink::ui::header<1u>(x)"
        self.assertEqual(stack.header_painter(Image({sdk: ""})), sdk)
        self.assertEqual(stack.header_painter(Image({sdk: "", PAINT: ""})), PAINT)
        self.assertIsNone(stack.header_painter(Image({"other": ""})))


if __name__ == "__main__":
    unittest.main()
