"""Guard the task routes of the XTC chapter picker."""

import unittest

from linked import ConfigError
import list_frame as frame
import replay_owners as owners
import xtc_chapters as xtc


class XtcChapters(unittest.TestCase):
    def picker(self):
        again, copy = xtc.REPLAY + "deliver", xtc.REPLAY + "copy"
        return {owners.CHAPTERS: {again, copy}, again: {frame.REPLAY}, copy: {frame.SLEEP + "described"},
                xtc.OWNER + "present": {frame.PREPARE}, xtc.REPLAY + "valid": {xtc.TEXT},
                xtc.REPLAY + "resource": {xtc.TEXT}, **{xtc.OWNER + name: set() for name in xtc.METHODS},
                xtc.OWNER + "render": {xtc.LAYOUT}, xtc.SERVICE + "exit": {"xp_native_menu_forget"}}

    def test_every_linked_call_of_the_list(self):
        direct = self.picker()
        picker = xtc.Routes(direct, str)
        self.assertEqual(set(picker.entries()), {*xtc.METHODS, "exit"})
        self.assertIn(xtc.GROUP, frame.SCREENS)
        edges = []
        picker.bind(lambda *edge: edges.append(edge), "refresh")
        labels = {caller for _, caller, target, _ in edges if target == xtc.OWNER + "label"}
        self.assertEqual(labels, {xtc.TEXT, xtc.REPLAY + "copy::{closure#0}"})
        self.assertIn((xtc.GROUP, xtc.OWNER + "present", "refresh", "chapters/replay.rs:"), edges)
        xtc.Routes({**direct, xtc.REPLAY + "copy": {frame.CAPTURE + "Described>"}}, str)
        for caller, callees in self.picker().items():
            if callees and caller != xtc.SERVICE + "exit":
                with self.subTest(caller=caller), self.assertRaisesRegex(ConfigError, "Changed .*XTC chapter list"):
                    xtc.Routes({**direct, caller: set()}, str)
        direct[xtc.SERVICE + "exit"] = set()
        with self.assertRaisesRegex(ConfigError, "chapter exit"):
            picker.entries()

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
