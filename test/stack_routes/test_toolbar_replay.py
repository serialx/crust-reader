"""Guard the stored reader toolbar: its writers, tables, requests and arms."""

from collections import defaultdict
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from linked import ConfigError
import popup_layer as popups
import replay
import replay_owners as owners
import toolbar_replay as toolbar

WRITERS = {
    toolbar.ROOT: (toolbar.MODULE + "record", toolbar.SESSION + "prepare_toolbar"),
    toolbar.LIST_ROOT: (f"<{toolbar.MODULE}pending::Frame>::prepare",),
    toolbar.PAINT: (toolbar.DELIVER,),
    toolbar.PENDING_PAINT: (toolbar.BORROW,),
    toolbar.FEED: (f"<{toolbar.MODULE}pending::Direct>::new",),
    toolbar.BASELINE: (f"<{toolbar.MODULE}pending::Frame>::new", toolbar.MODULE + "pending::pending"),
}


class Dialogs:
    """The names of dialog_routes.py that the toolbar uses."""
    raster, copy, fresh, prepare = "raster", "copy list", "fresh", "list prepare"
    own = {kind: "list " + kind for kind in (*toolbar.OPERATIONS, "redrawScratch", "planBytes")}

    @staticmethod
    def detached(n, kind, base):
        return base[kind] if n == "use" else None


def routes():
    r = toolbar.Routes.__new__(toolbar.Routes)
    r.direct, r.fixed, r.dialogs = defaultdict(set), defaultdict(set), Dialogs()
    r.pages = {kind: {"xp_epub_" + kind, "xp_reader_action_" + kind} for kind in toolbar.OPERATIONS}
    r.page = {kind: {"xp_epub_" + kind} for kind in toolbar.OPERATIONS}
    r.names = {n: "slot " + n for names in r.pages.values() for n in names}
    r.reset, r.scene = popups.RESET, {"valid", "paint"}
    r.raster, r.labels, r.below, r.free, r.drop, r.dialog = "raster", "labels", "below", "free", "drop", "dialog"
    return r


def linked(requests=toolbar.REQUESTS):
    names = [*WRITERS, *toolbar.OPERATIONS.values(), toolbar.BYTES]
    functions = {n: dict(address=f"{0x42000000 + 16 * i:x}") for i, n in enumerate(names)}
    blocks = defaultdict(str)
    for name, writers in WRITERS.items():
        for writer in writers:
            blocks[writer] += f'1: addi a0,a0,2 # {functions[name]["address"]} <{name}>\n'
    blocks[toolbar.ROOT] += "".join(f"1: addi a0,a0,2 # {at} <{toolbar.LIVE}{table}>\n"
                                    for at, table in (("3c000000", "ONCE"), ("3c000020", "REPEATED")))
    for caller, op in requests.items():
        blocks[caller] += f"1: li\ta0,{op}\n2: jal\t42001000 <{toolbar.PREPARE}>\n"
    blocks[toolbar.MODULE + "pending::pending"] += f"2: jal\t42002000 <{toolbar.QUERY}>\n"
    blocks[toolbar.QUERY] = "1: lw\ta0,56(a5)\n2: ret\n"
    at = lambda n: int(functions[n]["address"], 16)
    band, release, prepare, pixels = (at(toolbar.OPERATIONS[k]) for k in ("band", "release", "prepare", "releasePixels"))
    words = {0x3c000000: [band, release, 0, 0, 0, at(toolbar.BYTES), 1],
             0x3c000020: [band, release, prepare, pixels, 0, at(toolbar.BYTES), 1]}
    return functions, dict(blocks), words


class ToolbarReplay(unittest.TestCase):
    def test_every_premise_is_pinned(self):
        manifest = Path(toolbar.__file__).with_name("toolbar-replay.sha256")
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            files = [root / line.split()[1] for line in manifest.read_text().splitlines()]
            for file in files:
                file.parent.mkdir(parents=True, exist_ok=True)
                file.write_bytes((owners.ROOT / file.relative_to(root)).read_bytes())
            toolbar.check_sources(root)
            for file in files:
                original = file.read_bytes()
                file.write_bytes(original + b"// changed\n")
                with self.subTest(file=file.name), self.assertRaisesRegex(ConfigError, "Review toolbar replay"):
                    toolbar.check_sources(root)
                file.write_bytes(original)

    def test_missing_swapped_and_new_slots(self):
        toolbar.check_slots({"g": dict(toolbar.SLOTS), "h": {"Other.PresentationSource.replay": "x"}})
        for slot in toolbar.SLOTS:
            for change in ({}, {slot: "other"}):
                slots = {k: v for k, v in toolbar.SLOTS.items() if k != slot} | change
                with self.subTest(slot=slot, change=change), self.assertRaisesRegex(ConfigError, "toolbar bindings"):
                    toolbar.check_slots({"g": slots})
        with self.assertRaisesRegex(ConfigError, "toolbar bindings"):
            toolbar.check_slots({"g": {**toolbar.SLOTS, "ToolbarOnce.DetachedRows.prepare": "x"}})

    def test_writers_and_tables(self):
        functions, blocks, words = linked()
        with patch.object(toolbar, "_elf_words", lambda elf, at, count: words[at]):
            found = toolbar.evidence(functions, blocks, b"")
            self.assertEqual((found["ONCE"], found["REPEATED"]), (words[0x3c000000], words[0x3c000020]))
            for row in words.values():
                for i in range(7):
                    original, row[i] = row[i], 2
                    with self.subTest(word=i), self.assertRaisesRegex(ConfigError, "Changed toolbar table"):
                        toolbar.evidence(functions, blocks, b"")
                    row[i] = original
            for name in WRITERS:
                extra = f'1: addi a0,a0,2 # {functions[name]["address"]} <{name}>\n'
                with self.subTest(new=name), self.assertRaisesRegex(ConfigError, "Review writers of"):
                    toolbar.evidence(functions, {**blocks, "other": extra}, b"")
            with self.assertRaisesRegex(ConfigError, "Missing toolbar table"):
                toolbar.evidence(functions, {**blocks, toolbar.ROOT: ""}, b"")

    def test_dialog_request_may_be_inlined_into_its_callers(self):
        functions, blocks, words = linked(toolbar.INLINED_REQUESTS)
        with patch.object(toolbar, "_elf_words", lambda elf, at, count: words[at]):
            toolbar.evidence(functions, blocks, b"")
            for caller, op in toolbar.INLINED_REQUESTS.items():
                changed = blocks[caller].replace(f"li\ta0,{op}", f"li\ta0,{op + 1}")
                missing = blocks[caller].replace(f"<{toolbar.PREPARE}>", "<other>")
                for block in (changed, missing):
                    with self.subTest(caller, block=block), self.assertRaisesRegex(
                            ConfigError, "Review toolbar requests"):
                        toolbar.evidence(functions, {**blocks, caller: block}, b"")

    def test_the_release_may_also_defer(self):
        release = f"<{toolbar.MODULE}pending::Frame>::release"
        for table in (toolbar.REQUESTS, toolbar.INLINED_REQUESTS):
            functions, blocks, words = linked({n: op for n, op in table.items() if n != toolbar.DEFER_REQUEST})
            both = blocks[release] + blocks[release].replace("li\ta0,3", "li\ta0,5")
            with patch.object(toolbar, "_elf_words", lambda elf, at, count: words[at]):
                toolbar.evidence(functions, {**blocks, release: both}, b"")
                # Neither request may be missing, and no other one may join them.
                for body in (blocks[release], both.replace("li\ta0,3", "li\ta0,5"), both.replace("li\ta0,5", "li\ta0,4"),
                             both + blocks[release].replace("li\ta0,3", "li\ta0,1")):
                    with self.subTest(body=body), self.assertRaisesRegex(ConfigError, "Review toolbar requests"):
                        toolbar.evidence(functions, {**blocks, release: body}, b"")

    def test_each_request_is_one_known_constant(self):
        functions, blocks, words = linked()
        with patch.object(toolbar, "_elf_words", lambda elf, at, count: words[at]):
            for caller, op in toolbar.REQUESTS.items():
                changed = blocks[caller].replace(f"li\ta0,{op}", f"li\ta0,{op + 1}")
                with self.subTest(caller), self.assertRaisesRegex(ConfigError, "Review toolbar requests"):
                    toolbar.evidence(functions, {**blocks, caller: changed}, b"")
            pending = toolbar.MODULE + "pending::pending"
            # Only this function asks, and the leaf calls nothing.
            ask = f"2: jal\t42002000 <{toolbar.QUERY}>\n"
            for change in ({pending: blocks[pending].replace(ask, "")}, {"other": ask},
                           {toolbar.QUERY: "1: jal\t42003000 <other>\n"}, {toolbar.QUERY: "1: jalr\ta5\n"}):
                with self.subTest(change), self.assertRaisesRegex(ConfigError, "Review toolbar baseline query"):
                    toolbar.evidence(functions, {**blocks, **change}, b"")
        call = "2: jal\t10 <entry>\n"
        self.assertEqual(popups.requests({"a": "1: li\ta0,3\n" + call, "entry": call}, "entry"), {("a", 3)})
        for body in (call, "1: li\ta0,3\n1: mv\ta0,s1\n" + call):
            with self.subTest(body), self.assertRaisesRegex(ConfigError, "Unknown request"):
                popups.requests({"a": body}, "entry")
        two = {"a": "1: li\ta0,3\n" + call + "1: li\ta0,4\n" + call}
        self.assertEqual(popups.requests(two, "entry"), {("a", 3), ("a", 4)})

    def test_the_arms_of_both_receipts(self):
        r = routes()
        r.direct[toolbar.DELIVER] = {"reset"}
        out = r.outgoing
        self.assertEqual(out(toolbar.DIRECT, toolbar.DELIVER, "visit"), {"reset", "visit"})
        self.assertEqual(out(toolbar.DIRECT, toolbar.DELIVER, None), {"reset"})
        self.assertEqual(out(toolbar.LIST, toolbar.DELIVER, None), {"reset", "list redrawScratch"})
        self.assertEqual(out(toolbar.PENDING, toolbar.BORROW, "visit"), {"visit"})
        self.assertEqual(out(toolbar.DIRECT, toolbar.PAINT, None), {"xp_toolbar_band"})
        self.assertEqual(out(toolbar.LIST, toolbar.PAINT, None), {"list band"})
        # The direct toolbar rebuilds the page. The list also holds the labels.
        self.assertEqual(out(toolbar.DIRECT, r.reset, None), {"xp_epub_release"})
        self.assertEqual(out(toolbar.LIST, r.reset, None), r.pages["release"])
        self.assertEqual(out(toolbar.DIRECT, toolbar.ROWS + "prepare", None), {"xp_epub_prepare"})
        self.assertEqual(out(toolbar.DIRECT, "xp_ui_plan_scene", None), {"valid", "paint"})
        self.assertIsNone(out(toolbar.LIST, "xp_ui_plan_scene", None))
        self.assertEqual(out(toolbar.LIST, toolbar.PREPARE, None), {"copy list"})
        self.assertIsNone(out(toolbar.DIRECT, "other", None))

    def test_unknown_rows_stop_the_audit(self):
        r = routes()
        self.assertEqual(r.rows(toolbar.LIST, "any", "PresentationRows.paint"), {toolbar.PAINT, toolbar.PENDING_PAINT})
        self.assertEqual(r.rows(toolbar.DIRECT, "fresh", "band"), set())
        self.assertEqual(r.rows(toolbar.LIST, "use", "band"), r.pages["band"])
        for group, n in ((toolbar.DIRECT, "use"), (toolbar.LIST, "other")):
            with self.assertRaisesRegex(ConfigError, "Unresolved rows in the toolbar replay"):
                r.rows(group, n, "band")

    def test_only_a_later_sleep_picture_rebuilds_the_strip(self):
        r = routes()

        def behind(slot, visitor, repeat, ready):
            self.assertEqual((visitor, repeat, ready), (None, True, False))
            return {None: ((slot,), 0)}

        def below(root):
            return r.below_receipt(behind, root, lambda n: ((n,), 0), (("dialog paint",), 8), len)

        for root, rebuilt in ((toolbar.ROOT, False), (toolbar.LIST_ROOT, False), (toolbar.FEED, False),
                              (toolbar.OPERATIONS["prepare"], True), ("list prepare", True)):
            nested, tails = below(root)
            for name in r.pages["prepare"]:
                self.assertEqual(nested[name][None][0], ("slot " + name,) if rebuilt else (name,))
            # A receipt continues into the page. Its finished rows do not.
            self.assertEqual({toolbar.PAGE, toolbar.READER} <= set(nested), root in toolbar.ROOTS)
            self.assertEqual((toolbar.DELIVER, r.reset) in tails, root in toolbar.ROOTS)
        self.assertEqual(tails[toolbar.DROP, toolbar.PREPARE][0], (toolbar.PREPARE, "drop", "free", "drop"))
        # The dialog tail starts at each caller that this image has, inlined or not.
        self.assertNotIn((toolbar.DIALOG_REQUEST, toolbar.PREPARE), tails)
        inlined = toolbar.INLINED_REQUESTS.keys() - toolbar.REQUESTS.keys()
        self.assertEqual(len(inlined), 2)
        for callers in ({toolbar.DIALOG_REQUEST}, inlined):
            r = routes()
            r.direct.update({caller: {toolbar.PREPARE} for caller in callers})
            _, tails = below(toolbar.ROOT)
            for caller in {toolbar.DIALOG_REQUEST} | inlined:
                expected = ((toolbar.PREPARE, "dialog", "dialog paint"), 8) if caller in callers else None
                self.assertEqual(tails.get((caller, toolbar.PREPARE)), expected)

    def test_the_model_lock_is_found_by_its_call(self):
        name = "ActivityManager::begin(int)::{lambda()#%d}::_FUN()"
        graph = {name % 1: {"vPortExitCritical"}, name % 2: {"vPortEnterCritical"}, "other": {"vPortEnterCritical"}}
        self.assertEqual(toolbar.Routes.locks(graph), ("2", "1"))
        with self.assertRaisesRegex(ConfigError, "Ambiguous model lock"):
            toolbar.Routes.locks({**graph, name % 3: {"vPortExitCritical"}})
        with self.assertRaisesRegex(ConfigError, "Missing model lock"):
            toolbar.Routes.locks({name % 1: {"vPortExitCritical"}})

    def test_the_toolbar_has_no_limit_of_its_own(self):
        import budgets
        self.assertLessEqual(set(toolbar.ROOTS), set(owners.KNOWN))
        self.assertFalse(set(toolbar.ROOTS) & {n.split("/")[0] for n in (*budgets.LOOP, *budgets.RENDER)})
        policy = replay.POLICY.read_text()
        for slot, name in toolbar.SLOTS.items():
            self.assertIn(f"rustslot {slot} {name} ", policy)


if __name__ == "__main__":
    unittest.main()
