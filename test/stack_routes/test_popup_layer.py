"""Guard the audit of the Rust popup layer: its steps, its takes and what runs after a route."""

from pathlib import Path
import shutil
import tempfile
import unittest

from linked import ConfigError
import popup_layer as popups
import replay


def blocks(steps=None):
    steps = steps or {caller: popups.STEPS.index(step) for caller, step in popups.CALLS.items()}
    call = lambda n, target: f"1: li\ta0,{n}\n2: jal\t10 <{target}>\n"
    return {**{caller: call(n, popups.FRAME) for caller, n in steps.items()},
            popups.LIVE: call(0, popups.TOOLBAR), popups.FRAME: "10: ret\n"}


class PopupLayer(unittest.TestCase):
    def test_each_caller_gets_only_its_own_step(self):
        def bind(body, frame=0, targets=popups.STEPS):
            direct = {popups.FRAME: set(targets), **{caller: {popups.FRAME, "own"} for caller in popups.CALLS}}
            popups.bind_steps({popups.FRAME: dict(frame=frame)}, direct, body)
            return direct

        direct = bind(blocks())
        for caller, step in popups.CALLS.items():
            self.assertEqual(direct[caller], {step, "own"})
        good = {caller: popups.STEPS.index(step) for caller, step in popups.CALLS.items()}
        for steps in ({**good, popups.ABOVE: 0}, {**good, "another": 1}, {k: v for k, v in good.items() if k != popups.VISIT}):
            with self.assertRaisesRegex(ConfigError, "Review the list frame steps"):
                bind(blocks(steps))
        with self.assertRaisesRegex(ConfigError, "Unknown request"):
            bind({**blocks(), popups.ABOVE: f"1: mv\ta0,s1\n2: jal\t10 <{popups.FRAME}>\n"})
        for kwargs in (dict(frame=16), dict(targets=popups.STEPS[1:])):
            with self.assertRaisesRegex(ConfigError, "Review the list frame entry"):
                bind(blocks(), **kwargs)

    def test_a_layer_table_may_not_change(self):
        def slots(**changed):
            table = {f"{popups.OWNER}.{key}": name for key, name in popups.SLOTS.items()}
            return {"all": {**table, "Menu.PresentationSource.replay": "xp_menu_replay", **changed}}

        table = slots()
        self.assertEqual(popups.split_slots(table), popups.SLOTS)
        self.assertEqual(table["all"], {"Menu.PresentationSource.replay": "xp_menu_replay"})
        with self.assertRaisesRegex(ConfigError, "Review the popup layer bindings"):
            popups.split_slots(slots(**{popups.OWNER + ".DetachedRows.more": "xp_popup_layer_more"}))

    def test_the_sources_prove_every_take(self):
        popups.check_takes()
        source = "src/components/ListBandPresentation.cpp"
        header = "src/components/ListBandPresentation.h"
        overlay = "rust/crates/xp-ffi/src/app/scene/overlay.rs"
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            for name in ("src", "lib"):
                shutil.copytree(popups.ROOT / name, root / name, ignore=lambda at, names: [
                    n for n in names if not (Path(at) / n).is_dir() and not n.endswith(".cpp") and n != Path(header).name])
            (root / overlay).parent.mkdir(parents=True)
            shutil.copy(popups.ROOT / overlay, root / overlay)
            popups.check_takes(root)
            for path, old, new, message in (
                (header, "publishPopup && !raster", "publishPopup", "conditions of a taken list frame"),
                (source, "if (rows.popup != popup) return false;", "", "gives its frame away"),
                (overlay, "defer: !repeat && !sleep,", "defer: true,", "leave the saved popups out"),
                ("src/activities/util/ViewerBands.cpp", "frame->replay(receipt, false);", "frame->replay(receipt);",
                 "keep their popup"),
                ("src/activities/util/ViewerBands.cpp", "frame->prepareRaster(", "frame->other(", "lent raster"),
            ):
                text = (root / path).read_text()
                self.assertIn(old, text)
                (root / path).write_text(text.replace(old, new))
                with self.subTest(path=path, old=old), self.assertRaisesRegex(ConfigError, message):
                    popups.check_takes(root)
                (root / path).write_text(text)

    def test_work_after_a_route_is_charged_without_that_route(self):
        frames = {"task": 16, popups.ABOVE: 16, popups.ASK: 48, "list": 1000, "label": 700}
        asked = ("task", popups.ABOVE, popups.ASK)
        paths = {popups.ASK: [("render", asked)]}
        sites = {popups.ASK: [dict(kind=replay.REPLAY, mode="visit", pc="1")]}
        slots = {replay.REPLAY: {"Menu.PresentationSource.replay": "xp_menu_replay"}}

        def behind(slot, visitor, *flags):
            return {"xp_menu_replay": (("list",), 0)}

        def after(slot, chain, late, rows):
            return popups.keeper(chain), [(("label",), 8)]

        result = replay.measure(paths, sites, slots, {popups.ASK: "visitor"}, {}, behind, after,
                                replay.costs(frames, set()))
        route, later = result["routes"]
        self.assertEqual((route["prefix"], route["total"]), (asked, 16 + 16 + 48 + 1000))
        self.assertEqual((later["prefix"], later["total"], later["step"]), (asked[:-1], 16 + 16 + 700 + 8, "after"))
        # Both parts have the limit of one route.
        self.assertEqual(popups.question(route), asked)
        self.assertEqual(tuple(popups.question(later)), asked)

    def test_the_ends_of_a_chain(self):
        self.assertEqual(popups.asker(("a", popups.ABOVE, popups.ASK)), ("a",))
        self.assertEqual(popups.asker(("a", popups.SHOW, popups.CAPTURE)), ("a", popups.SHOW, popups.CAPTURE))
        self.assertEqual(popups.captured_by(("a", popups.SHOW, popups.CAPTURE)), popups.SHOW)
        self.assertIsNone(popups.captured_by((popups.CAPTURE,)))
        self.assertTrue(popups.transient(("a", popups.SHOW, popups.CAPTURE)))
        # A sleep picture of a layer asks for rows that can be prepared again.
        self.assertFalse(popups.transient(("xp_native_sleep_capture", popups.ROWS, popups.CAPTURE)))

    def test_each_popup_before_sleep_has_a_route(self):
        rows = [dict(task="loop", prefix=(name, popups.SUBMIT), total=100 + i) for i, name in enumerate(popups.LANES.values())]
        self.assertEqual(sorted(popups.lanes(rows).values()), [100, 101, 102])
        self.assertEqual(popups.lanes([*rows, dict(rows[0], total=500), dict(rows[1], prefix=(rows[1]["prefix"][0],), total=900)]),
                         popups.lanes(rows) | {"loop/" + next(iter(popups.LANES)): 500})
        with self.assertRaisesRegex(ConfigError, "Missing popup before sleep"):
            popups.lanes(rows[1:])


if __name__ == "__main__":
    unittest.main()
