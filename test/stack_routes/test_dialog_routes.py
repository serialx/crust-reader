"""Guard the parent below a floating dialog, the native list copy and the replay of a dialog."""

import unittest

import budgets
import dialog_routes as dialog
from linked import ConfigError
import replay
import replay_owners as owners
import replay_reader as reader


def native():
    """A graph with the names that dialog_routes.py looks up."""
    copy, once = "captureListOperands(", "ListBandPresentation::releaseDetachedRows("
    names = [copy + end for end in ("#1}::_FUN(void*, int, int)", "#1}::_FUN(void*)", "#2}::_FUN(void*)",
                                    "#3}::_FUN(void*)", "#4}::_FUN(void*)")]
    names += [once + f"#{i}}}::_FUN(void*)" for i in (1, 2, 3)]
    direct = {n: set() for n in names}

    def one(start, end=""):
        return next((n for n in names if n.startswith(start) and n.endswith(end)), start + end)

    direct[dialog.CAPTURE] = {dialog.UNDERLAY}
    direct[dialog.UNDERLAY] = {"RustActivityAdapter::captureDialogUnderlay("}
    direct[dialog.ANON + "SleepList::prepare("] = {"ListBandPresentation::useDetachedUnderlay(", "DetachedRows::reset("}
    return direct, one


def routes():
    return dialog.Routes(*native())


def ending(slot, visitor, repeat):
    assert (visitor, repeat) == (None, True)
    return {None: ((slot,), 0)}


class DialogRoutes(unittest.TestCase):
    def test_a_changed_parent_is_refused(self):
        for caller, lost, reason in ((dialog.CAPTURE, dialog.UNDERLAY, "parent of a dialog"),
                                     (dialog.UNDERLAY, "RustActivityAdapter::captureDialogUnderlay(", "parent of a dialog"),
                                     (dialog.ANON + "SleepList::prepare(", "DetachedRows::reset(", "list underlay")):
            direct, one = native()
            direct[caller].discard(lost)
            with self.assertRaisesRegex(ConfigError, reason):
                dialog.Routes(direct, one)

    def test_each_stored_call_reaches_its_own_rows(self):
        found = routes()
        self.assertEqual(reader.ROWS["prepare"], {"xp_epub_rows_prepare", "xp_epub_repeat_prepare",
                                                  "xp_reader_action_prepare"})
        self.assertEqual(found.detached("PresentationSource::deliver(", "band", reader.ROWS), {found.own["band"]})
        self.assertEqual(found.detached(found.own["band"], "band", reader.ROWS), {found.frozen_band})
        for caller, kind in ((found.prepare, "prepare"), (found.underlay, "band"), (found.frozen_band, "band"),
                             (found.own["releasePixels"], "releasePixels")):
            self.assertEqual(found.detached(caller, kind, reader.ROWS), reader.ROWS[kind])
        self.assertIn(found.frozen["release"], found.detached(found.reset, "release", reader.ROWS))
        self.assertIsNone(found.detached("other", "band", reader.ROWS))

    def test_only_a_later_sleep_picture_builds_the_parent_again(self):
        found = routes()
        for rebuilt in (False, True):
            nested = found.parents(ending, rebuilt)
            self.assertEqual(nested[found.list][None][0], ("RecordedList.parent",))
            self.assertEqual(nested[reader.ROOT][None][0], ("EpubPage.PresentationSource.replay",))
            self.assertEqual(nested[found.prepare][None][0], ("RecordedList.rebuild",) if rebuilt else (found.prepare,))
            self.assertEqual(nested[found.own["band"]][None][0], ("RecordedList.band",))
            for kind, names in reader.ROWS.items():
                for name in names:
                    self.assertEqual(nested[name][None][0] == (name,), kind == "prepare" and not rebuilt)
        self.assertLessEqual({n[0] for row in nested.values() for n in [row[None][0]] if n[0].startswith("RecordedList.")},
                             set(found.entries()))

    def test_the_first_paint_copies_the_parent(self):
        page = ("task", dialog.PERCENT + "paint", dialog.CAPTURE)
        interval = ("task", "settings", dialog.CAPTURE)
        rows = list(routes().painting([("render", page), ("render", interval)], ending, len))
        self.assertEqual({r["prefix"][1]: r["tail"] for r in rows},
                         {page[1]: ("EpubPage.PresentationSource.replay",), "settings": (dialog.UNDERLAY, "RecordedList.parent")})
        self.assertEqual([r["total"] for r in rows], [len(r["prefix"]) + len(r["tail"]) for r in rows])
        for one in (page, interval):
            with self.assertRaisesRegex(ConfigError, "Missing first paint"):
                list(routes().painting([("render", one)], ending, len))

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
