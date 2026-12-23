"""Guard the task routes of the XTC chapter picker."""

import unittest

from linked import ConfigError
import replay_owners as owners
from screen_stack import Image
import xtc_chapters as xtc


class XtcChapters(unittest.TestCase):
    def picker(self):
        frame = xtc.ANON + "ChapterLabels::"
        names = [frame + n for n in ("freeze(", "text(", "paint()valid::_FUN(void*, unsigned long, unsigned long)",
                                     "paint()::_FUN(void*, XpGlyphTarget const*, XpUiCommand const*, XpUiRect)",
                                     "describe(", "describe(SleepListLeaf const&)",
                                     "describe(::_FUN(void*, XpGlyphTarget const*, XpUiCommand const*, XpUiRect)")]
        names += ["prepareXtcChapters(", "installXtcChapters(", "deliverXtcChapters(", "captureSleepList("]
        direct = {n: set() for n in names}
        direct["prepareXtcChapters("] = {"installXtcChapters(", "deliverXtcChapters("}

        def one(start, end=None):
            found = [n for n in names if n.startswith(start) and (n.endswith(end) if end else n == start)]
            self.assertEqual(len(found), 1, (start, end))
            return found[0]
        return direct, one

    def test_delivery_forms_and_linked_arms(self):
        direct, one = self.picker()
        picker = xtc.Routes(direct, one)
        children = {"captureSleepList(", "ListBandPresentation::deliver("}
        self.assertEqual(picker.outgoing(xtc.SLOT, picker.deliver, children, True), {picker.copy})
        self.assertEqual(picker.outgoing(xtc.SLOT, picker.deliver, children, False), children - {picker.copy})
        self.assertEqual(picker.outgoing(xtc.SLOT, "other", children, False), children)
        arms = {picker.install, picker.deliver, "other"}
        self.assertEqual(picker.outgoing(xtc.SLOT, picker.prepare, arms, False), {picker.deliver})
        self.assertEqual(picker.outgoing(xtc.GROUP + ".render", picker.prepare, arms, False), arms - {picker.deliver})
        for name in xtc.METHODS:
            direct[xtc.OWNER + name] = set()
        direct[xtc.SERVICE + "exit"] = {"xp_native_menu_forget"}
        self.assertEqual(set(picker.entries()), {*xtc.METHODS, "exit"})
        direct[xtc.SERVICE + "exit"] = set()
        with self.assertRaisesRegex(ConfigError, "chapter exit"):
            picker.entries()
        direct[picker.prepare] = {picker.install}
        with self.assertRaisesRegex(ConfigError, "preparation or delivery"):
            xtc.Routes(direct, one)

    def test_only_a_released_frame_is_dropped(self):
        names = {"prepareXtcChapters(": "prepare", "deliverXtcChapters(": "native"}
        chain = [owners.CHAPTERS, xtc.REPLAY + "deliver", "xp_native_simple_band_prepare", "prepare", "native"]
        image = Image.__new__(Image)
        image.frame = dict.fromkeys(chain, 16)
        image.proof, image.restored = {}, {}
        # Two jumps from the first caller. One of them keeps its frame.
        image.blocks = {n: f"{16 * i:x} <{n}>:\n" for i, n in enumerate(chain)}
        for i, j in ((0, 1), (2, 3), (3, 4)):
            image.blocks[chain[i]] += f"{16 * i + 4:x}:\tj\t{16 * j:x} <{chain[j]}>\n"
        image.blocks[chain[0]] += f"6:\tjal\t10 <{chain[1]}>\n"
        image.cfi = {0: [(0, "sp+0"), (6, "sp+80")], 32: [(32, "sp+160"), (34, "sp+0")], 48: [(48, "sp+0")]}
        rows = xtc.released(image, names.__getitem__)
        self.assertEqual([(r["caller"], r["callee"]) for r in rows], [("prepare", "native"), (chain[2], "prepare")])
        image.blocks["prepare"] = "30 <prepare>:\n"
        Image.outgoing.cache_clear()
        with self.assertRaises(AssertionError):
            xtc.released(image, names.__getitem__)

    def test_every_entry_keeps_its_task_prefix(self):
        entries = dict(enter="enter", exit="leave", render="render")
        paths = {"enter": [("loop", ("task", "enter"))],
                 "leave": [("loop", ("task", xtc.SERVICE + "exit", "leave")), ("render", ("draw", "leave"))],
                 "render": [("render", ("draw", "render"))]}

        def behind(slot, visitor):
            return {None: ((slot, "tail"), 5)}

        rows = xtc.routes(paths, entries, behind, len, ("render", "panel"))
        self.assertEqual([(r["name"], r["task"]) for r in rows],
                         [("enter", "loop"), ("exit", "loop"), ("render", "render"), ("refresh", "render")])
        self.assertEqual(rows[1]["chain"], ("task", xtc.SERVICE + "exit", xtc.GROUP + ".exit", "tail"))
        self.assertEqual(rows[1]["total"], 9)
        paths["leave"] = [("render", ("draw", "leave"))]
        with self.assertRaisesRegex(ConfigError, "No task route for XTC chapter exit"):
            xtc.routes(paths, entries, behind, len, ("render", "panel"))

    def test_ordinary_limit(self):
        rows = [dict(name="input", task="loop", total=t) for t in (100, 7392)]
        lines, bad = xtc.budgets(dict(routes=rows), dict(loop=7392, render=5856))
        self.assertEqual((lines, bad), ([("xtc-chapters/loop/input", 7392, 7392)], []))
        rows[1]["total"] = 7393
        _, bad = xtc.budgets(dict(routes=rows), dict(loop=7392, render=5856))
        self.assertEqual(bad, [("xtc-chapters/loop/input", 7393, 7392)])

    def test_the_picture_ends_before_its_reader_returns(self):
        def reason(*chain):
            return owners.exclusion(chain, "capture", owners.CHAPTERS)

        for n in (owners.EPUB + "render", owners.AFTER_JOIN, owners.TRANSFER + "exit",
                  owners.SECTION_RESULT, *owners.SYNC_PROGRESS, *owners.SHELL_EXIT.values()):
            self.assertTrue(reason(n), n)
        for n in (owners.BEFORE_SLEEP, "SleepNetwork::join(bool)", "xp_native_sleep_capture",
                  "ScreenshotUtil::withSource(", "SerialScreenshotState writeSerialScreenshot", "new"):
            self.assertIsNone(reason(n), n)


if __name__ == "__main__":
    unittest.main()
