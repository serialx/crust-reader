"""Guard the stored dialog replay: its writers, both parents and its released frame."""

import unittest

import budgets
import dialog_routes as dialog
from linked import ConfigError
import replay
import replay_owners as owners
import replay_reader as reader
from screen_stack import Image


def native():
    """A graph with the names that dialog_routes.py looks up."""
    copy, once = "captureListOperands(", "ListBandPresentation::releaseDetachedRows("
    names = [copy + end for end in ("#1}::_FUN(void*, int, int)", "#1}::_FUN(void*)", "#2}::_FUN(void*)",
                                    "#3}::_FUN(void*)", "#4}::_FUN(void*)")]
    names += [once + f"#{i}}}::_FUN(void*)" for i in (1, 2, 3)]
    direct = {n: set() for n in names}

    def one(start, end=""):
        return next((n for n in names if n.startswith(start) and n.endswith(end)), start + end)

    deliver, prepare, reset = dialog.ANON + "deliverDialog(", dialog.ANON + "SleepList::prepare(", "DetachedRows::reset("
    direct[deliver] = {"RustActivityAdapter::captureDialogUnderlay(", "captureRestoredPercentPage(",
                       "captureSleepList(", "PresentationSource::deliver(", reset}
    direct[prepare] = {"ListBandPresentation::useDetachedUnderlay(", reset}
    direct["captureRestoredPercentPage("] = {"page capture"}
    direct[one(copy, "#1}::_FUN(void*)")] = {"delete list"}
    direct["delete list"] = {reset}
    direct[reset] = set()
    return direct, one


def routes():
    direct, one = native()
    result = dialog.Routes(direct, one)
    result.base = {kind: {result.own[kind]} | reader.ROWS[kind] for kind in dialog.OPERATIONS}
    return result


class DialogRoutes(unittest.TestCase):
    def test_only_the_two_painters_store_the_record(self):
        functions = {owners.DIALOG: dict(address="10")}
        store = "4: addi a1,a1,16 # 10 <xp_dialog_replay>"
        blocks = {**dict.fromkeys(dialog.WRITERS, store), owners.DIALOG: store, "other": "nop"}
        self.assertEqual(dialog.writers(functions, blocks), sorted(dialog.WRITERS))
        for changed in ({**blocks, "other": store}, {**blocks, dialog.WRITERS[1]: "nop"}):
            with self.assertRaisesRegex(ConfigError, "dialog receipt writers"):
                dialog.writers(functions, changed)

    def test_a_retained_frame_stops_the_audit(self):
        def image(cfa):
            result = Image.__new__(Image)
            result.frame = {dialog.ENTRY: 160, "native": 80}
            result.proof, result.restored = {}, {}
            result.blocks = {dialog.ENTRY: f"0 <{dialog.ENTRY}>:\n4:\tj\t10 <native>\n", "native": "10 <native>:\n"}
            result.cfi = {0: [(0, cfa)]}
            return result
        row, = dialog.released(image("sp+0"), lambda _: "native")
        self.assertEqual((row["caller"], row["callee"]), (dialog.ENTRY, "native"))
        with self.assertRaisesRegex(ConfigError, "retained dialog preparation frame"):
            dialog.released(image("sp+160"), lambda _: "native")

    def test_changed_delivery_is_refused(self):
        for caller, lost, reason in (("deliverDialog(", "captureRestoredPercentPage(", "dialog delivery"),
                                     ("SleepList::prepare(", "DetachedRows::reset(", "list underlay")):
            direct, one = native()
            direct[dialog.ANON + caller].discard(lost)
            with self.assertRaisesRegex(ConfigError, reason):
                dialog.Routes(direct, one)

    def test_each_stored_call_reaches_its_own_rows(self):
        found = routes()
        self.assertEqual(reader.ROWS["prepare"], {"xp_epub_rows_prepare", "xp_epub_repeat_prepare",
                                                  "xp_reader_action_prepare"})
        self.assertEqual(found.detached(found.adapter, "band"), {found.own["band"]})
        self.assertEqual(found.detached(found.own["band"], "band"), {found.frozen_band})
        for caller, kind in ((found.prepare, "prepare"), (found.underlay, "band"), (found.frozen_band, "band"),
                             (found.own["releasePixels"], "releasePixels")):
            self.assertEqual(found.detached(caller, kind), {found.own[kind]} | reader.ROWS[kind])
        self.assertIn(found.frozen["release"], found.detached(found.reset, "release"))
        self.assertIsNone(found.detached("other", "band"))

    def test_only_a_later_sleep_picture_builds_the_parent_again(self):
        found = routes()
        def behind(slot, visitor, repeat):
            self.assertEqual((visitor, repeat), (None, True))
            return {None: ((slot,), 0)}
        for root, rebuilt in ((owners.DIALOG, False), (found.prepare, True)):
            nested, tails = found.parents(behind, root)
            self.assertEqual(nested[found.list][None][0], ("RecordedList.parent",))
            self.assertEqual(nested["page capture"][None][0], ("EpubPage.parent",))
            self.assertEqual(tails[found.prepare, found.prepare][0],
                             ("RecordedList.rebuild",) if rebuilt else (found.prepare,))
            for name in reader.ROWS["prepare"]:
                self.assertEqual(nested[name][None][0] == (name,), not rebuilt)
            self.assertEqual(tails[found.underlay, found.own["band"]][0], (found.own["band"], "RecordedList.pixels"))

    def test_joined_rows_meet_both_ordinary_limits(self):
        def report(total):
            result = dict(tails=[], routes=[], maxima={})
            row = dict(task="loop", prefix=("a", "b"), pc="1", kind="prepare", tail=("c",), extra=8)
            dialog.join(result, [dict(row, total=total - 1), dict(row, total=total)])
            self.assertEqual(len(result["tails"]), 1)
            self.assertEqual(result["maxima"]["loop/dialog rows: prepare"]["total"], total)
            return result["routes"]
        for limits in (budgets.IN_MEMORY, budgets.ALL):
            self.assertEqual(budgets.replay_budgets(report(limits["loop"]), limits)[1], [])
            self.assertEqual(budgets.replay_budgets(report(limits["loop"] + 1), limits)[1],
                             [("replay/loop/dialog rows: prepare", limits["loop"] + 1, limits["loop"])])

    def test_a_dialog_result_never_replays_the_dialog(self):
        def reason(*chain):
            return owners.exclusion(chain, "capture", owners.DIALOG)
        self.assertEqual(reason(owners.TRANSFER + "returned", owners.TRANSFER_RUN + "restart", owners.POPUP_DRAW),
                         "transfer")
        self.assertEqual(reason(owners.EPUB + "render"), "epub-render")
        for chain in ((owners.BEFORE_SLEEP,), (owners.TOAST,), ("xp_native_sleep_capture",), ("unknown",)):
            self.assertIsNone(reason(*chain))
        self.assertIn(owners.DIALOG, owners.KNOWN)
        self.assertNotIn(owners.DIALOG, {name.split("/")[0] for name in (*budgets.LOOP, *budgets.RENDER)})
        self.assertIn("rustslot Dialog.PresentationSource.replay xp_dialog_replay", replay.POLICY.read_text())


if __name__ == "__main__":
    unittest.main()
