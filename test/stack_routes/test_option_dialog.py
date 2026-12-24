"""The path from an option popup to its label uses the Rust painter, never the native one."""
import unittest

from overlay_rebind import route_dialog
import popup_layer as popups

SDK_LAYOUT = "void freeink::ui::layoutText<freeink::ui::optionDialog<17u>(x)>(y)"
SDK_BUTTON = "void freeink::ui::button<17u>(x)"
START = "ReaderOptionAccess::start(x)"
CLONE = "refreshSharedUiThemeTokens(short) [clone .isra.0]"
PAINT = ["xp_ffi::app::text_paint::paint", "xp_ffi::app::text_paint::draw", "<xp_ffi::text_run::Run>::paint_styled"]


def route(*sdk):
    steps = ["start", *sdk, "end"]
    route_dialog(steps, 1, lambda prefix: START, {START: f"<{CLONE}>"})
    return steps


class OptionDialog(unittest.TestCase):
    def test_both_paths(self):
        native = ("target text", "xp_native_draw_pixels")
        self.assertEqual(route(SDK_BUTTON, *native), ["start", popups.DIALOG, popups.DIALOG_PAINT, *PAINT, "end"])
        self.assertEqual(route(SDK_LAYOUT, "width", *native),
                         ["start", popups.DIALOG, popups.DIALOG_PAINT, popups.DIALOG_LINES, *PAINT, "end"])

    def test_the_theme_is_read_before_the_painter(self):
        self.assertEqual(route("refreshSharedUiThemeTokens(target)", "refreshSharedUiThemeTokens(short)"),
                         ["start", popups.DIALOG, popups.DIALOG_SOURCE + "begin", START,
                          CLONE, "end"])

    def test_another_ending_stops_the_audit(self):
        with self.assertRaises(AssertionError):
            route("other", "xp_native_draw_pixels")
        with self.assertRaises(ValueError):
            route(SDK_BUTTON, "target text")


if __name__ == "__main__":
    unittest.main()
