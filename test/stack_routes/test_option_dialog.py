"""The path from a frozen option popup to its label follows linked calls only."""
import unittest

from overlay_rebind import route_dialog

HELPER = "void OptionPopup::paintContent<true, OptionPopup, 17u>(x)"
PAINT = "void option_dialog::paint<17u, OptionPopup::paintContent<true, OptionPopup, 17u>(x)::{lambda(int)#1}>(y)"
STEP = PAINT.removeprefix("void ") + "::{lambda(char const*, freeink::ui::TextStyle)#1}::operator()(z) const"
LINES = "option_dialog::paintLines(x)"
LAYOUT = "void freeink::ui::layoutText<option_dialog::paintLines(x)::{lambda(z)#1}>(y)"
ARGS = "(freeink::ui::Rect, char const*, freeink::ui::TextStyle)"
TEXT = "freeink::ui::GfxRendererTarget::text" + ARGS
RECORDED = "RecordingUiTarget::text" + ARGS
SDK_LAYOUT = "void freeink::ui::layoutText<freeink::ui::optionDialog<17u>(x)>(y)"
SITE = "  4200: 000780e7 jalr\ta5\n"


def call(name):
    return f"  4200: 0ef jal\t42000000 <{name}>\n"


class OptionDialog(unittest.TestCase):
    def setUp(self):
        self.blocks = {HELPER: call(PAINT), PAINT: call(STEP) + SITE, STEP: call(LINES), LINES: call(LAYOUT),
                       LAYOUT: SITE, RECORDED: call(TEXT), TEXT: ""}

    def route(self, *sdk):
        def edge(a, b):
            assert f"<{b}>" in self.blocks[a], (a, b)
            return a, b

        att, steps = dict(edges=[]), ["start", HELPER, *sdk, TEXT, "end"]
        route_dialog(steps, 1, dict.fromkeys(self.blocks), self.blocks, att, {}, "label", edge)
        return steps[2:-2], [(e["caller"], e["callee"]) for e in att["edges"]]

    def test_both_paths(self):
        self.assertEqual(self.route("void freeink::ui::button<17u>(x)"), ([PAINT, RECORDED], [(PAINT, RECORDED)]))
        self.assertEqual(self.route(SDK_LAYOUT, "width"),
                         ([PAINT, STEP, LINES, LAYOUT, RECORDED], [(LAYOUT, RECORDED)]))
        self.blocks[PAINT] = call(LINES) + SITE
        self.assertEqual(self.route(SDK_LAYOUT, "width")[0], [PAINT, LINES, LAYOUT, RECORDED])

    def test_a_missing_call_stops_the_audit(self):
        for name in (HELPER, STEP, LINES, LAYOUT, RECORDED):
            with self.subTest(name=name):
                self.setUp()
                self.blocks[name] = ""
                with self.assertRaises(AssertionError):
                    self.route(SDK_LAYOUT, "width")
        self.setUp()
        self.blocks[PAINT] = ""
        with self.assertRaises(AssertionError):
            self.route("void freeink::ui::button<17u>(x)")

    def test_other_endings_stay(self):
        steps = [HELPER, "refreshSharedUiThemeTokens(x)", "end"]
        route_dialog(steps, 0, {}, {}, {}, {}, "theme", None)
        self.assertEqual(steps, [HELPER, "refreshSharedUiThemeTokens(x)", "end"])


if __name__ == "__main__":
    unittest.main()
