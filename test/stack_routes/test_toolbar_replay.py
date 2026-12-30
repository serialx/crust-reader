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

TABLES = [f"3c000000 0000001c r {toolbar.LIVE}ONCE", f"3c000020 0000001c r {toolbar.LIVE}REPEATED"]
WRITERS = {
    toolbar.ROOT: (toolbar.MODULE + "record", toolbar.SESSION + "prepare_toolbar"),
    toolbar.PAINT: (toolbar.DELIVER,),
    toolbar.PENDING_PAINT: (toolbar.BORROW,),
    toolbar.FEED: (f"<{toolbar.MODULE}pending::Direct>::new",),
    toolbar.BASELINE: (f"<{toolbar.MODULE}pending::Frame>::new", toolbar.MODULE + "pending::pending"),
}


# The compiler can inline deliver into the receipt, with the drops of its rows.
INLINED = {**WRITERS, toolbar.PAINT: (toolbar.ROOT,)}


def routes():
    r = toolbar.Routes.__new__(toolbar.Routes)
    r.direct, r.fixed, r.fresh = defaultdict(set), defaultdict(set), "fresh"
    r.pages = {kind: {"xp_epub_" + kind, "xp_reader_action_" + kind} for kind in toolbar.OPERATIONS}
    r.page = {kind: {"xp_epub_" + kind} for kind in toolbar.OPERATIONS}
    r.names = {n: "slot " + n for names in r.pages.values() for n in names}
    r.reset, r.scene = popups.RESET, {"valid", "paint"}
    r.deliver, r.dropped = toolbar.DELIVER, popups.RESET
    return r


def linked(requests=toolbar.REQUESTS, writers_of=WRITERS):
    names = [*WRITERS, *toolbar.OPERATIONS.values(), toolbar.BYTES]
    functions = {n: dict(address=f"{0x42000000 + 16 * i:x}") for i, n in enumerate(names)}
    blocks = defaultdict(str)
    for name, writers in writers_of.items():
        for writer in writers:
            if name == toolbar.FEED:
                blocks[writer] += f'10: 03070713 addi a4,a4,48 # {functions[name]["address"]} <{name}>\n14: c838 sw a4,80(s0)\n'
            else:
                blocks[writer] += f'1: addi a0,a0,2 # {functions[name]["address"]} <{name}>\n'
    blocks[toolbar.ROOT] += ("20: 3c000637 lui a2,0x3c000\n"
                             "24: 00060613 mv a2,a2\n"
                             "28: 3c000637 lui a2,0x3c000\n"
                             f"2c: 02060613 addi a2,a2,32 # 3c000020 <{toolbar.LIVE}REPEATED>\n")
    for caller, op in requests.items():
        blocks[caller] += f"1: li\ta0,{op}\n2: jal\t42001000 <{toolbar.PREPARE}>\n"
    blocks[toolbar.MODULE + "pending::pending"] += f"2: jal\t42002000 <{toolbar.QUERY}>\n"
    if writers_of is WRITERS:
        functions[toolbar.DELIVER] = dict(address="42000900")
    blocks[toolbar.QUERY] = "1: lw\ta0,56(a5)\n2: ret\n"
    at = lambda n: int(functions[n]["address"], 16)
    band, release, prepare, pixels = (at(toolbar.OPERATIONS[k]) for k in ("band", "release", "prepare", "releasePixels"))
    words = {0x3c000000: [band, release, 0, 0, 0, at(toolbar.BYTES), 1],
             0x3c000020: [band, release, prepare, pixels, 0, at(toolbar.BYTES), 1]}
    return functions, dict(blocks), words


class ToolbarReplay(unittest.TestCase):
    def test_aligned_table_accepts_only_the_matching_target(self):
        body = linked()[1][toolbar.ROOT]
        load = f"addi a2,a2,0 # 3c000000 <{toolbar.LIVE}ONCE>"
        expanded = body.replace("mv a2,a2", load)
        self.assertEqual(toolbar.table_address(body, TABLES, "ONCE"), 0x3c000000)
        self.assertEqual(toolbar.table_address(expanded, TABLES, "ONCE"), 0x3c000000)
        for old, new in (("3c000000", "3c001000"), ("ONCE", "OTHER"), ("a2,a2", "a2,a1"),
                         ("00060613", "00160613"), ("24:", "26:"), (",0 #", ",1 #")):
            with self.subTest(change=new), self.assertRaises(ConfigError):
                toolbar.table_address(expanded.replace(old, new, 1), TABLES, "ONCE")

    def test_table_below_the_page_boundary(self):
        name = toolbar.LIVE + "ONCE"
        body = f"10: 3c001637 lui a2,0x3c001\n14: f8060613 addi a2,a2,-128 # 3c000f80 <{name}>\n"
        symbols = [f"3c000f80 0000001c r {name}"]
        self.assertEqual(toolbar.table_address(body, symbols, "ONCE"), 0x3c000f80)
        with self.assertRaises(ConfigError):
            toolbar.table_address(body.replace("f8060613", "f8460613"), symbols, "ONCE")

    def test_table_address_must_match_the_load(self):
        functions, blocks, words = linked()
        body = blocks[toolbar.ROOT]
        with patch.object(toolbar, "_elf_words", lambda elf, at, count: words[at]):
            for old, new in (("3c000637 lui a2,0x3c000", "3c001637 lui a2,0x3c001"),
                             ("00060613", "00160613"), ("mv a2,a2", "mv a2,a1"),
                             ("24:", "26:"), ("02060613 addi a2,a2,32", "02460613 addi a2,a2,36")):
                with self.subTest(change=new), self.assertRaisesRegex(ConfigError, "Missing toolbar table"):
                    toolbar.evidence(functions, {**blocks, toolbar.ROOT: body.replace(old, new, 1)}, b"", TABLES)
            wrong = [TABLES[0].replace("3c000000", "3c001000"), TABLES[1]]
            with self.assertRaisesRegex(ConfigError, "Missing toolbar table"):
                toolbar.evidence(functions, blocks, b"", wrong)

    def test_aligned_feed_writer(self):
        functions, blocks, words = linked()
        writer, = WRITERS[toolbar.FEED]
        functions[toolbar.FEED]["address"] = "421ef000"
        functions["another"] = dict(address="421ee000")
        symbols = ["421ef000 00000020 T xp_toolbar_feed", "421ee000 00000020 t another"]
        body = ("421eed9e: 421ef737 lui a4,0x421ef\n"
                "421eeda2: 00070713 mv a4,a4\n"
                "421eeda6: 03442a23 sw s4,52(s0)\n"
                "421eedaa: 4781 li a5,0\n"
                "421eedac: dc1c sw a5,56(s0)\n"
                "421eedae: dc54 sw a3,60(s0)\n"
                "421eedb0: c03c sw a5,64(s0)\n"
                "421eedb2: c838 sw a4,80(s0)\n")

        def prove(candidate, extra=""):
            listing = {**blocks, writer: candidate, "other": extra}
            refs = replay.function_references(functions, listing, symbols)
            return toolbar.evidence(functions, refs, b"", TABLES)[toolbar.FEED]

        with patch.object(toolbar, "_elf_words", lambda elf, at, count: words[at]):
            self.assertEqual(set(prove(body)), {writer})
            for fault, candidate in {
                "other function": body.replace("421ef", "421ee"),
                "different register": body.replace("00070713 mv a4,a4", "00070793 mv a5,a4"),
                "interposed instruction": body.replace("421eeda2:", "421eeda2: 0001 nop\n421eeda4:"),
                "nonconsecutive PCs": body.replace("421eeda2:", "421eeda4:"),
                "real compressed move": body.replace("00070713", "873a"),
                "wrong immediate": body.replace("00070713", "00170713"),
                "wrong slot": body.replace("c838 sw a4,80", "c878 sw a4,84"),
                "overwritten": body.replace("li a5,0", "li a4,0"),
            }.items():
                with self.subTest(fault=fault), self.assertRaises(ConfigError):
                    prove(candidate)
            with self.assertRaisesRegex(ConfigError, "Review writers"):
                prove(body, body)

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
            found = toolbar.evidence(functions, blocks, b"", TABLES)
            self.assertEqual((found["ONCE"], found["REPEATED"]), (words[0x3c000000], words[0x3c000020]))
            for row in words.values():
                for i in range(7):
                    original, row[i] = row[i], 2
                    with self.subTest(word=i), self.assertRaisesRegex(ConfigError, "Changed toolbar table"):
                        toolbar.evidence(functions, blocks, b"", TABLES)
                    row[i] = original
            for name in WRITERS:
                extra = f'1: addi a0,a0,2 # {functions[name]["address"]} <{name}>\n'
                with self.subTest(new=name), self.assertRaisesRegex(ConfigError, "Review writers of"):
                    toolbar.evidence(functions, {**blocks, "other": extra}, b"", TABLES)
            with self.assertRaisesRegex(ConfigError, "Missing toolbar table"):
                # The receipt also holds the inlined writer of the pending rows.
                kept = "\n".join(line for line in blocks[toolbar.ROOT].splitlines() if toolbar.PENDING_PAINT in line)
                toolbar.evidence(functions, {**blocks, toolbar.ROOT: kept}, b"", TABLES)

    def test_the_receipt_can_hold_the_delivery(self):
        functions, blocks, words = linked(writers_of=INLINED)
        with patch.object(toolbar, "_elf_words", lambda elf, at, count: words[at]):
            toolbar.evidence(functions, blocks, b"", TABLES)
            with self.assertRaisesRegex(ConfigError, "Review writers of"):
                toolbar.evidence({**functions, toolbar.DELIVER: dict(address="42000900")}, blocks, b"", TABLES)
        drop = "10:\t4250\tlw\ta2,4(a2)\n12:\t852e\tmv\ta0,a1\n14:\t9602\tjalr\ta2\n"
        self.assertEqual(toolbar.drops(drop), {"14"})
        self.assertEqual(toolbar.drops(drop.replace("4(a2)", "16(a2)")), set())
        self.assertEqual(toolbar.drops(drop.replace("jalr\ta2", "jalr\ts3")), set())
        r = routes()
        r.deliver, r.dropped = toolbar.ROOT, toolbar.OPERATIONS["release"]
        _, tails = r.below_receipt(lambda slot, *_: {None: ((slot,), 8)}, toolbar.ROOT)
        self.assertEqual(tails, {(toolbar.ROOT, r.dropped): (("ToolbarRepeat.DetachedRows.release",), 8)})

    def test_every_request_is_pinned(self):
        functions, blocks, words = linked(toolbar.REQUESTS)
        with patch.object(toolbar, "_elf_words", lambda elf, at, count: words[at]):
            toolbar.evidence(functions, blocks, b"", TABLES)
            for caller, op in toolbar.REQUESTS.items():
                changed = blocks[caller].replace(f"li\ta0,{op}", f"li\ta0,{op + 1}")
                missing = blocks[caller].replace(f"<{toolbar.PREPARE}>", "<other>")
                for block in (changed, missing):
                    with self.subTest(caller, block=block), self.assertRaisesRegex(
                            ConfigError, "Review toolbar requests"):
                        toolbar.evidence(functions, {**blocks, caller: block}, b"", TABLES)

    def test_the_release_may_defer_the_update_itself(self):
        release = f"<{toolbar.MODULE}pending::Frame>::release"
        functions, blocks, words = linked({release: 0})
        with patch.object(toolbar, "_elf_words", lambda elf, at, count: words[at]):
            toolbar.evidence(functions, blocks, b"", TABLES)
            # The request may not be missing, and no other one may take its place or join it.
            once = blocks[release]
            for body in ("", once.replace("li\ta0,0", "li\ta0,1"), once + once.replace("li\ta0,0", "li\ta0,1")):
                with self.subTest(body=body), self.assertRaisesRegex(ConfigError, "Review toolbar requests"):
                    toolbar.evidence(functions, {**blocks, release: body}, b"", TABLES)

    def test_each_request_is_one_known_constant(self):
        functions, blocks, words = linked()
        with patch.object(toolbar, "_elf_words", lambda elf, at, count: words[at]):
            for caller, op in toolbar.REQUESTS.items():
                changed = blocks[caller].replace(f"li\ta0,{op}", f"li\ta0,{op + 1}")
                with self.subTest(caller), self.assertRaisesRegex(ConfigError, "Review toolbar requests"):
                    toolbar.evidence(functions, {**blocks, caller: changed}, b"", TABLES)
            pending = toolbar.MODULE + "pending::pending"
            # Only this function asks, and the leaf calls nothing.
            ask = f"2: jal\t42002000 <{toolbar.QUERY}>\n"
            for change in ({pending: blocks[pending].replace(ask, "")}, {"other": ask},
                           {toolbar.QUERY: "1: jal\t42003000 <other>\n"}, {toolbar.QUERY: "1: jalr\ta5\n"}):
                with self.subTest(change), self.assertRaisesRegex(ConfigError, "Review toolbar baseline query"):
                    toolbar.evidence(functions, {**blocks, **change}, b"", TABLES)
        call = "2: jal\t10 <entry>\n"
        self.assertEqual(popups.requests({"a": "1: li\ta0,3\n" + call, "entry": call}, "entry"), {("a", 3)})
        for body in (call, "1: li\ta0,3\n1: mv\ta0,s1\n" + call):
            with self.subTest(body), self.assertRaisesRegex(ConfigError, "Unknown request"):
                popups.requests({"a": body}, "entry")
        two = {"a": "1: li\ta0,3\n" + call + "1: li\ta0,4\n" + call}
        self.assertEqual(popups.requests(two, "entry"), {("a", 3), ("a", 4)})

    def test_the_arms_of_the_receipt(self):
        r = routes()
        r.direct[toolbar.DELIVER] = {"reset"}
        out = r.outgoing
        self.assertEqual(out(toolbar.DELIVER, "visit"), {"reset", "visit"})
        self.assertEqual(out(toolbar.DELIVER, None), {"reset"})
        self.assertEqual(out(toolbar.BORROW, "visit"), {"visit"})
        self.assertEqual(out(toolbar.PAINT, None), {"xp_toolbar_band"})
        # The toolbar rebuilds the page, not the labels above it.
        self.assertEqual(out(r.reset, None), {"xp_epub_release"})
        self.assertEqual(out(toolbar.ROWS + "prepare", None), {"xp_epub_prepare"})
        self.assertEqual(out("xp_ui_plan_scene", None), {"valid", "paint"})
        self.assertEqual(out(toolbar.PREPARE, None), set())
        self.assertIsNone(out("other", None))

    def test_unknown_rows_stop_the_audit(self):
        r = routes()
        self.assertEqual(r.rows("any", "PresentationRows.paint"), {toolbar.PAINT, toolbar.PENDING_PAINT})
        self.assertEqual(r.rows("fresh", "band"), set())
        with self.assertRaisesRegex(ConfigError, "Unresolved rows in the toolbar replay"):
            r.rows("other", "band")

    def test_only_a_later_sleep_picture_rebuilds_the_strip(self):
        r = routes()

        def behind(slot, visitor, repeat, ready):
            self.assertEqual((visitor, repeat, ready), (None, True, False))
            return {None: ((slot,), 0)}

        def below(root):
            return r.below_receipt(behind, root)

        for root, rebuilt in ((toolbar.ROOT, False), (toolbar.FEED, False), (toolbar.OPERATIONS["prepare"], True)):
            nested, tails = below(root)
            for name in r.pages["prepare"]:
                self.assertEqual(nested[name][None][0], ("slot " + name,) if rebuilt else (name,))
            # A receipt continues into the page. Its finished rows do not.
            self.assertEqual(toolbar.PAGE in nested, root in toolbar.ROOTS)
            self.assertEqual((toolbar.DELIVER, r.reset) in tails, root in toolbar.ROOTS)

    def test_title_slots_survive_missing_inline_names(self):
        # INPUT1's title calls. GNU addr2line can omit inner functions while
        # still reporting the instruction's source line as the first location.
        device = f"<{toolbar.LIVE}Device<{toolbar.LIVE}Unstaged> as {toolbar.LIVE}recipe::Ports>::"
        title = device + "title::<record>"
        receive = "xp_ffi::app::epub::book::with_text::receive::<<" + toolbar.LIVE
        lock, unlock = "xp_platform_model_lock", "xp_platform_model_unlock"
        direct = {title: set(), lock: {"vPortEnterCritical"}, unlock: {"vPortExitCritical"},
                  toolbar.SESSION + "with_chapter_title::title": {"OUTLINED_FUNCTION_1"},
                  toolbar.ROOT: {title}}
        lines = {
            "xp_ui_plan_scene": ["ui_plan.rs:1558", "ui_plan.rs:1575"],
            f"<{toolbar.LIVE}Detached>::open": ["direct.rs:384"],
            toolbar.ROWS + "prepare": ["render/actions.rs:141"],
            popups.RESET: [popups.RESET_LINE],
            toolbar.OPERATIONS["band"]: ["render/actions.rs:126"],
            toolbar.OPERATIONS["releasePixels"]: ["render/actions.rs:154"],
            toolbar.PAINT: ["render/actions.rs:126"],
            toolbar.DELIVER: ["render/actions.rs:131", "direct.rs:497"],
            toolbar.BORROW: ["pending.rs:334"],
            "xp_ffi::app::epub::book_owner::queries::toc": ["queries.rs:177"],
            device + "actions": ["direct.rs:250"],
        }
        traces = {n: [(str(i), [n], [line]) for i, line in enumerate(loc)] for n, loc in lines.items()}
        traces[title] = [
            ("42189ccc", [toolbar.SESSION + "with_chapter_title"], ["./crates/xp-ffi/src/app/epub/mod.rs:302"]),
            ("42189cd8", [toolbar.SESSION + "model::Unlock as Drop"], ["./crates/xp-ffi/src/app/epub/mod.rs:299"]),
        ]
        body = ("42189cca: 5d28 lw a0,116(a0)\n42189ccc: 9502 jalr a0\n"
                "42189cd6: 5d68 lw a0,120(a0)\n42189cd8: 9502 jalr a0\n")

        def paths(code):
            def one(prefix, suffix):
                return next((n for n in direct if n.startswith(prefix) and n.endswith(suffix)), "facts")

            return toolbar.Routes({receive, toolbar.DELIVER}, direct, traces, one, lambda *_: None, {},
                                  "fresh", routes().pages, {}, {}, {title: code}).fixed[title]

        self.assertEqual(paths(body), {lock, unlock})
        traces[title][1][1][0] = "core::ptr::drop_glue"
        self.assertEqual(paths(body), {lock, unlock})
        for wrong in ("120(a0)", "112(a0)"):
            with self.assertRaisesRegex(ConfigError, "42189ccc"):
                paths(body.replace("116(a0)", wrong))
        with self.assertRaisesRegex(ConfigError, "42189cd8"):
            paths(body.replace("120(a0)", "116(a0)"))
        with self.assertRaisesRegex(ConfigError, "42189ccc"):
            paths(body.replace("lw a0,116", "lw a1,116"))
        traces[title].pop()
        with self.assertRaisesRegex(ConfigError, "Missing"):
            paths(body)

    def test_the_model_lock_is_found_by_its_call(self):
        lock, unlock = "xp_platform_model_lock", "xp_platform_model_unlock"
        graph = {lock: {"vPortEnterCritical"}, unlock: {"vPortExitCritical"}}
        self.assertEqual(toolbar.Routes.locks(graph), (lock, unlock))
        for changed in ({lock: graph[lock]}, {**graph, lock: graph[unlock]},
                        {**graph, unlock: {"other", "vPortExitCritical"}}):
            with self.assertRaisesRegex(ConfigError, "Changed model lock"):
                toolbar.Routes.locks(changed)

    def test_the_toolbar_has_no_limit_of_its_own(self):
        import budgets
        self.assertLessEqual(set(toolbar.ROOTS), set(owners.KNOWN))
        self.assertFalse(set(toolbar.ROOTS) & {n.split("/")[0] for n in (*budgets.LOOP, *budgets.RENDER)})
        policy = replay.POLICY.read_text()
        for slot, name in toolbar.SLOTS.items():
            self.assertIn(f"rustslot {slot} {name} ", policy)


if __name__ == "__main__":
    unittest.main()
