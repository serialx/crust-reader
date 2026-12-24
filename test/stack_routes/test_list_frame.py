"""Guard the audit of the Rust list frame: no screen without a line, and no feed of another owner."""

from pathlib import Path
import tempfile
import unittest
from collections import defaultdict
from unittest import mock

from linked import ConfigError
import list_frame as frame
import popup_layer as popups

FRAMES = {n: 16 for n in (frame.REPLAY, frame.PAINT, frame.POPUP, frame.FEED, *frame.OPERATIONS.values())}
SCREEN = {"Menu": ("xp_ffi::app::menu::leaf", "xp_ffi::app::menu::known")}


def graph(**more):
    return defaultdict(set, {"xp_menu_replay": {"xp_ffi::app::menu::again"}, "xp_ffi::app::menu::again": {frame.REPLAY},
                             "xp_ffi::app::menu::show": {frame.PREPARE}, "xp_home_replay": {"native"}, **more})


def register(direct, frames=FRAMES, **roots):
    slots = defaultdict(dict)
    slots["PresentationSource.replay"] = {"Menu.PresentationSource.replay": "xp_menu_replay",
                                          "Home.PresentationSource.replay": "xp_home_replay",
                                          **{f"{k}.PresentationSource.replay": v for k, v in roots.items()}}
    with mock.patch.object(frame, "check_sources"):
        return frame.register(slots, frames, direct), slots


class ListFrame(unittest.TestCase):
    def test_every_screen_has_a_line(self):
        with mock.patch.dict(frame.SCREENS, SCREEN, clear=True):
            installers, slots = register(graph())
            self.assertEqual(installers, {"xp_ffi::app::menu::show"})
            self.assertEqual(slots["band"], {"ListFrame.DetachedRows.band": "xp_layered_band"})
            self.assertEqual(slots["DisplaySource.paint"], {"ListFrame.DisplaySource.paint": "xp_layered_feed"})
            with self.assertRaisesRegex(ConfigError, r"no line \['Home'\]"):
                register(graph(xp_home_replay={frame.REPRODUCE}))
            with self.assertRaisesRegex(ConfigError, r"no screen \['Menu'\]"):
                register(graph(xp_menu_replay={"native"}, **{"xp_ffi::app::menu::again": set(), "xp_other": {frame.REPLAY}}))
            # A caller that no stored replay reaches, for example behind another table.
            with self.assertRaisesRegex(ConfigError, "Another caller of the Rust list frame"):
                register(graph(unknown={frame.REPLAY}))
            with self.assertRaisesRegex(ConfigError, "Unlinked function"):
                register(graph(), {n: 1 for n in FRAMES if n != frame.FEED})
        with mock.patch.dict(frame.SCREENS, {}, clear=True), self.assertRaisesRegex(ConfigError, r"no line \['Menu'\]"):
            register(graph())

    def test_an_image_without_the_frame(self):
        with mock.patch.dict(frame.SCREENS, {}, clear=True):
            installers, slots = register(graph(**{"xp_ffi::app::menu::again": set(), "xp_ffi::app::menu::show": set()}), {})
            self.assertEqual((installers, set(slots)), (set(), {"PresentationSource.replay"}))
        with mock.patch.dict(frame.SCREENS, SCREEN, clear=True), self.assertRaisesRegex(ConfigError, "no screen"):
            register(graph(**{"xp_ffi::app::menu::again": set()}), {})

    def test_every_source_has_a_line(self):
        frame.check_sources()
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            file = root / "rust/crates/xp-ffi/src/app/menu.rs"
            file.parent.mkdir(parents=True)
            for text in ("layered::replay(app)", "layered::reproduce(app)", "use layered::{self, replay};",
                         "use super::layered::{\n    prepare, replay,\n};"):
                file.write_text(text)
                with self.subTest(text=text):
                    with mock.patch.dict(frame.SCREENS, SCREEN, clear=True):
                        frame.check_sources(root)
                    with mock.patch.dict(frame.SCREENS, {"Home": ("xp_ffi::app::home::leaf",) * 2}, clear=True):
                        with self.assertRaisesRegex(ConfigError, "Add the screen to list_frame.SCREENS: .*app/menu.rs"):
                            frame.check_sources(root)

    def test_a_loan_has_the_feed_of_its_installer(self):
        shown = ("task", "show", "refresh")
        for chain, own in ((shown, True), (("task", "refresh"), False), ((*shown, frame.toolbar.FINISH + "bool)"), False)):
            self.assertEqual(frame.foreign_feed("ListFrame.DisplaySource.paint", chain, {"show"}), not own)
            self.assertEqual(frame.foreign_feed("List.DisplaySource.paint", chain, {"show"}), own)

    def test_the_calls_of_a_screen(self):
        native = "ListBandPresentation::popup(void*, PopupRequest const&)"
        self.assertEqual(frame.outgoing(frame.SCENE, {"native record"}, {frame.SCENE: {"leaf"}}, None), {"leaf"})
        self.assertEqual(frame.outgoing(frame.REPLAY, {"new", frame.GIVE}, {}, "visitor"), {"new", "visitor"})
        self.assertEqual(frame.outgoing(frame.REPLAY, {"new", frame.GIVE}, {}, None), {"new", frame.GIVE})
        self.assertEqual(frame.outgoing(popups.POPUP_VISIT, {"take", native}, {}, "visitor"), {"take", frame.POPUP})
        self.assertIsNone(frame.outgoing("other", {"a"}, {}, None))


if __name__ == "__main__":
    unittest.main()
