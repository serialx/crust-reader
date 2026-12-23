"""Small synthetic linked images exercise the production edge and budget checks."""

import tempfile
import unittest
from pathlib import Path

import budgets
import linked
import replay
from graph_inventory import png_read_thunk
from current import CHILD_RESULT, DELIVER, POP_RESULT, bind_reader_record, result_path
from overlay_rebind import DIALOG_CREATE, DIALOG_OWNER, dialog_lifetimes, inline_binding
from budgets import check, KEYBOARD, OVERRUN, replay_alias, replay_budgets
import replay_owners as owners


class ReplayBudgets(unittest.TestCase):
    def setUp(self):
        capture = "(anonymous namespace)::PopupPresentation::capture()"
        toast = [owners.BEFORE_SLEEP, "xp_ffi::plugin::drain::replay", capture]
        section = [owners.EPUB + "book_initial_section", owners.EPUB + "book_popup", capture]
        option = [owners.TEXT_POPUP, "ReaderOptionAccess::request()"]
        self.rows = [
            dict(task="loop", prefix=toast, targets={
                "xp_qr_replay": dict(total=8064), "xp_text_settings_replay": dict(total=8032),
                "xp_crash_replay": dict(total=7808)}),
            dict(task="render", prefix=section, total=7264, targets={"xp_splash_replay": dict(total=7264)}),
            dict(task="render", prefix=option, total=6352, targets={"xp_text_settings_replay": dict(total=6352)}),
        ]

    def test_each_ceiling_rejects_one_more_frame(self):
        used, failures = replay_budgets(self.rows, replay.LIMITS)
        self.assertEqual(failures, [])
        self.assertEqual(len(used), 5)
        for row in self.rows:
            for target, value in row["targets"].items():
                name = row["task"] + "/" + target
                with self.subTest(name=name):
                    limit = value["total"]
                    self.assertEqual(used[name]["ceiling"], limit)
                    value["total"] += 16
                    self.assertEqual(replay_budgets(self.rows, replay.LIMITS)[1],
                                     [("replay/" + name, limit + 16, limit)])
                    value["total"] = limit

    def test_permanent_ceilings_allow_smaller_routes(self):
        for row in self.rows[1:]:
            for value in row["targets"].values():
                value["total"] = 5840
        self.assertEqual(replay_budgets(self.rows, replay.LIMITS)[1], [])

    def test_direct_section_start_has_its_own_limit_and_no_alias(self):
        path = ["wrapper", "trampoline", "loop", "xp_app_render", owners.EPUB + "render",
                budgets.SECTION_START, *self.rows[1]["prefix"][1:]]
        target = "xp_splash_replay"
        row = dict(task="render", prefix=path, total=6000, targets={target: dict(total=6000)})
        self.assertFalse(replay_alias("section-open-render-prefix", row))
        used, failures = replay_budgets(self.rows + [row], replay.LIMITS)
        self.assertEqual(failures, [])
        self.assertEqual(used["render/" + budgets.STARTUP]["ceiling"], 6000)
        row["targets"][target]["total"] += 16
        self.assertEqual(replay_budgets(self.rows + [row], replay.LIMITS)[1],
                         [("replay/render/" + budgets.STARTUP, 6016, 6000)])
        path.insert(5, "other")
        self.assertEqual(replay_budgets(self.rows + [row], replay.LIMITS)[1],
                         [("replay/render/" + target, 6016, 5856)])

    def test_physical_reserve_even_if_named_ceiling_is_too_high(self):
        from unittest.mock import patch
        self.assertEqual(budgets.RENDER_LIMIT, 8704)
        target = "xp_splash_replay"
        with patch.dict(budgets.RENDER, {target: 8720}):
            self.rows[1]["targets"][target]["total"] = 8720
            self.assertEqual(replay_budgets(self.rows, replay.LIMITS)[1],
                             [("replay/render/" + target, 8720, 8704)])

    def test_named_maximum_cannot_hide_another_caller(self):
        for row in self.rows:
            for target in row["targets"]:
                task = row["task"]
                limit = 7392 if task == "loop" else 5856
                other = dict(task=task, prefix=["other"], targets={target: dict(total=limit + 16)})
                with self.subTest(task=task, target=target):
                    self.assertEqual(replay_budgets(self.rows + [other], replay.LIMITS)[1],
                                     [("replay/" + task + "/" + target, limit + 16, limit)])

    def test_alias_requires_the_matching_popup_and_winning_target(self):
        for label, row in zip(("section-open-render-prefix", "native-textsettings-reject"), self.rows[1:]):
            self.assertTrue(replay_alias(label, row))
            self.assertFalse(replay_alias("other", row))
            self.assertFalse(replay_alias(label, dict(row, prefix=["other"])))
            self.assertFalse(replay_alias(label, dict(row, total=row["total"] + 16)))


class JoinedReplayBudgets(unittest.TestCase):
    # Linked X3 maxima, 23 Dec 2026. Keep both callers of each shared
    # export in the inventory while faulting the smaller pre-sleep route.
    cases = (
        ("loop", budgets.WIFI_POLL, "xp_menu_replay", "", 9024),
        ("loop", budgets.WIFI_POLL, "xp_recorded_list_replay", "", 8752),
        ("loop", budgets.WIFI_POLL, "xp_update_replay", "", 8864),
        ("loop", budgets.PRE_SLEEP, "xp_keyboard_prepare", "", 8032),
        ("loop", budgets.PRE_SLEEP, "xp_keyboard_replay", "", 8032),
        ("loop", budgets.PRE_SLEEP, "xp_menu_replay", "/pre-sleep", 8032),
        ("loop", budgets.PRE_SLEEP, "xp_recorded_list_replay", "/pre-sleep", 7760),
        ("loop", budgets.PRE_SLEEP, "xp_update_replay", "/pre-sleep", 7872),
        ("render", budgets.SETTINGS_OPTION, "xp_recorded_list_replay", "", 5984),
        ("loop", budgets.WIFI_POLL, "xp_wifi_replay", "", 8816),
        ("loop", budgets.WIFI_POLL, "xp_transfer_replay", "", 8928),
        ("loop", budgets.WIFI_POLL, "xp_catalog_replay", "", 8992),
        ("loop", budgets.WIFI_POLL, "xp_hub_replay", "", 9104),
        ("loop", budgets.WIFI_POLL, "xp_ko_settings_replay", "", 8992),
        ("loop", budgets.WIFI_POLL, "xp_manual_sync_replay", "", 9040),
        ("loop", budgets.WIFI_POLL, "xp_opds_replay", "", 9104),
        ("loop", budgets.WIFI_POLL, "xp_plugin_catalog_replay", "", 9120),
        ("loop", budgets.PRE_SLEEP, "xp_wifi_replay", "/pre-sleep", 7824),
        ("loop", budgets.PRE_SLEEP, "xp_transfer_replay", "/pre-sleep", 7936),
        ("loop", budgets.PRE_SLEEP, "xp_catalog_replay", "/pre-sleep", 8000),
        ("loop", budgets.PRE_SLEEP, "xp_hub_replay", "/pre-sleep", 8112),
        ("loop", budgets.PRE_SLEEP, "xp_ko_settings_replay", "/pre-sleep", 8000),
        ("loop", budgets.PRE_SLEEP, "xp_manual_sync_replay", "/pre-sleep", 8048),
        ("loop", budgets.PRE_SLEEP, "xp_opds_replay", "/pre-sleep", 8112),
        ("loop", budgets.PRE_SLEEP, "xp_plugin_catalog_replay", "/pre-sleep", 8128),
        ("loop", budgets.PRE_SLEEP, "xp_details_replay", "", 8048),
        ("loop", budgets.PRE_SLEEP, "xp_home_replay", "", 7776),
    ) + tuple(
        (task, prefix, target, name[len(target):], peak)
        for ((task, prefix, target), name), peak in zip(budgets.JOINED.items(), (
            # Transfer return and exit, in the order in replay_paths.py.
            7440, 7424, 7440, 7456, 7440, 7424, 7456, 7440, 7488, 7408, 7472, 7456,
            7520, 7440, 7504, 7424, 7488, 7408, 8784, 7488, 7408, 7472, 7456, 8752,
            8640, 8608, 7408, 7440, 7424, 7408, 8704, 7408, 8672, 7408, 8672, 8640,
            7408, 7440, 7424, 7408, 8704, 7408, 8672, 7408,
            # Manual sync, Home covers, Editor return and option popups.
            8480, 8768, 8400, 8624, 8688, 8656, 8688, 8400,
            6672, 6592, 6656, 6576, 6496, 6480, 6176,
            7424, 7424, 7440, 6272, 6256,
        ), strict=True)
    )

    def test_transfer_aliases_charge_only_the_named_continuation(self):
        for label, peak in (("d1-transfer-nonselection-noop", 8704), ("d1-transfer-child-exit", 7408)):
            target = "xp_transfer_replay"
            row, = [r for r in self.rows if budgets.replay_route(r, target) == target + "/" + label]
            row = dict(row, total=peak)
            self.assertTrue(replay_alias(label, row))
            self.assertFalse(replay_alias(label, dict(row, total=peak + 16)))
            self.assertFalse(replay_alias(label, dict(row, targets={"other": dict(total=peak)})))
            self.assertFalse(replay_alias(label, dict(row, prefix=["other", *row["prefix"]])))
            self.assertFalse(replay_alias(label, dict(row, task="render")))
            self.assertFalse(replay_alias("other", row))

    def setUp(self):
        self.rows = [dict(task=task, prefix=list(path), targets={target: dict(total=peak)})
                     for task, path, target, _, peak in self.cases]

    def test_exact_ceilings_and_one_more_frame(self):
        used, failures = replay_budgets(self.rows, replay.LIMITS)
        self.assertEqual(failures, [])
        self.assertEqual(len(self.cases), 9 + 2 + 46 + 25 + 1 + 8)
        self.assertEqual(len(used), len(self.cases))
        for row, (task, _, target, suffix, peak) in zip(self.rows, self.cases):
            name = task + "/" + target + suffix
            with self.subTest(name=name):
                self.assertEqual(used[name], dict(total=peak, ceiling=peak))
                fault = dict(row, targets={target: dict(total=peak + 16)})
                self.assertEqual(replay_budgets(self.rows + [fault], replay.LIMITS)[1],
                                 [("replay/" + name, peak + 16, peak)])

    def test_new_caller_or_target_keeps_ordinary_limit(self):
        for task, path, target, _, _ in self.cases:
            limit = 7392 if task == "loop" else 5856
            other_task = "render" if task == "loop" else "loop"
            self.assertIsNone(budgets.replay_route(dict(task=other_task, prefix=list(path)), target))
            changed = [*path[:-1], "other", path[-1]]
            for prefix, export in ((changed, target), (list(path), "xp_new_replay")):
                with self.subTest(task=task, target=export, prefix=prefix):
                    fault = dict(task=task, prefix=prefix, targets={export: dict(total=limit + 16)})
                    self.assertEqual(replay_budgets(self.rows + [fault], replay.LIMITS)[1],
                                     [("replay/" + task + "/" + export, limit + 16, limit)])


class ReplayRoutes(unittest.TestCase):
    def measure(self, extra, added=True):
        # A new policy line alone adds a second live target. Both the
        # caller and visitor stay live across the nested paint callback.
        frames = dict(loop=128, render=64, site=32, old=96, new=128,
                      visit=160, paint=64, deeper=extra, other=256)
        policy = ["rustslot First.PresentationSource.replay old # original",
                  "rustslot Rows.PresentationRows.paint paint"]
        if added:
            policy.append("rustslot Future.PresentationSource.replay new")
        slots = replay.bindings(policy, frames)
        sites = replay.inventory(slots, {
            "site": [("123", ["PresentationSource::withPresentationRows()"], [])],
            "visit": [("456", ["PresentationRows::paintRows()"], [])]})
        rows = {t: dict(task=t, chain=[t, "site"], total=frames[t]+32) for t in ("loop", "render")}
        paths = replay.prefixes(rows, {}, {"site"})
        size = replay.costs(frames, set())

        def behind(slot, visitor, repeat):
            root = slots[replay.REPLAY][slot]
            children = {"new": [visitor, "other"], visitor: sites[visitor][0]["targets"], "paint": ["deeper"]}
            return replay.continuations(root, lambda n: children.get(n, []), lambda n: None, size, {root, "paint"})

        result = replay.measure(paths, sites, slots, {"site": "visit"}, {}, behind, size)
        return result, replay.matched_totals(rows, result["routes"])

    def test_new_slot_includes_nested_visitor_and_trips_reserve(self):
        _, old = self.measure(512, added=False)
        self.assertEqual(old["render"]["total"], 192)
        result, live = self.measure(512)
        self.assertEqual(live["render"]["total"], 960)
        self.assertEqual(live["loop"]["total"], 1024)
        self.assertEqual(result["maxima"]["render/paint"]["total"], 960)
        self.assertEqual(result["maxima"]["loop/old"]["total"], 256)
        check("replay/render/new", 0, live["render"]["total"], replay.LIMITS["render"])
        result, fault = self.measure(5504)
        self.assertEqual(fault["render"]["total"], 5952)
        self.assertEqual(result["maxima"]["render/new"]["total"], 5952)
        with self.assertRaises(ValueError):
            check("replay/render/new", 0, fault["render"]["total"], replay.LIMITS["render"])

    def test_missing_target_and_unclassified_slot_fail_closed(self):
        with self.assertRaisesRegex(linked.ConfigError, "Unlinked rustslot"):
            replay.bindings(["rustslot New.PresentationSource.replay gone"], {})
        with self.assertRaisesRegex(linked.ConfigError, "Unknown replay slot"):
            replay.bindings(["rustslot New.Frame.unknown paint"], {"paint": 0})
        with self.assertRaisesRegex(linked.ConfigError, "No targets"):
            replay.inventory({}, {"site": [("123", ["PresentationSource::captureDetachedRows()"], [])]})
        with self.assertRaisesRegex(linked.ConfigError, "Missing linked dispatch"):
            replay.inventory({replay.PAINT: {"Rows.PresentationRows.paint": "paint"}}, {})
        with self.assertRaisesRegex(linked.ConfigError, "No task prefix"):
            replay.prefixes({}, {}, {"site"})

    def test_overlay_and_sleep_recheck_keep_the_full_prefix(self):
        rows = {"sleep": dict(task="loop", chain=["loop", "capture"], total=80)}
        paths = replay.prefixes(rows, {"capture": {"site"}}, {"site"})
        sites = {"site": [dict(pc="123", kind=replay.REPLAY, mode="capture")]}
        frames = dict(loop=64, capture=16, site=32, popup=48, parent=64, target=128)
        slots = {replay.REPLAY: {"New.PresentationSource.replay": "target"}}

        def behind(slot, visitor, repeat):
            self.assertIsNone(visitor)
            return {"target": (("target",), 0)}

        result = replay.measure(paths, sites, slots, {}, {"site": ("popup", "parent")}, behind,
                                replay.costs(frames, set()))
        self.assertEqual([r["total"] for r in result["routes"]], [240, 352])
        self.assertEqual(replay.matched_totals(rows, result["routes"])["sleep"]["total"], 352)

    def test_all_selected_depths_include_a_shared_replay_site(self):
        rows = {"direct": dict(task="loop", chain=["loopTask(void*)", "site", "old"], total=240),
                "nested": dict(task="loop", chain=["loopTask(void*)", "parent", "site"], total=384)}
        paths = replay.prefixes(rows, {}, {"site"})
        self.assertEqual(set(paths["site"]), {
            ("loop", ("vPortTaskWrapper", "loopTask(void*)", "site")),
            ("loop", ("vPortTaskWrapper", "loopTask(void*)", "parent", "site")),
        })
        results = [dict(prefix=p, dispatch_depth=len(p), total=len(p)*128) for _, p in paths["site"]]
        matched = replay.matched_totals(rows, results)
        self.assertEqual(matched["direct"]["total"], 384)
        self.assertEqual(matched["nested"]["total"], 512)

    def test_tail_charge_requires_proof_and_keeps_the_earlier_peak(self):
        frames = {"root": 96, "large": 512, "leaf": 32}
        path = tuple(frames)
        self.assertEqual(replay.costs(frames, set())(path), 640)
        self.assertEqual(replay.costs(frames, {("large", "leaf")})(path), 608)

    def test_selected_site_does_not_hide_another_linked_caller(self):
        rows = {"selected": dict(task="render", chain=["render", "site"]),
                "other": dict(task="loop", chain=["loop", "parent"])}
        graph = {"parent": {"new_caller"}, "new_caller": {"site"}}
        paths = replay.prefixes(rows, graph, {"site"})
        self.assertIn(("loop", ("loop", "parent", "new_caller", "site")), paths["site"])
        self.assertIn(("render", ("render", "site")), paths["site"])


class Routes(unittest.TestCase):
    def test_png_thunk_requires_unique_tail_to_read_file(self):
        header = "10000000 <(anonymous namespace)::read(void*)>:\n"
        other = header + "j 10000010 <other>\n"
        for op in ("j ", "jr -16(t1) # "):
            thunk = header + op + "10000020 <readFile>\n"
            self.assertEqual(png_read_thunk(other + thunk, "readFile"), thunk)
            with self.assertRaises(ValueError):
                png_read_thunk(thunk + thunk, "readFile")
        for op in ("jal ", "jalr -16(ra) # ", "jr -16(a5) # "):
            with self.subTest(op=op), self.assertRaises(ValueError):
                png_read_thunk(header + op + "10000020 <readFile>", "readFile")

    def measure(self, frame=32, target="10000020 <leaf>", instruction="j", body="OUTLINED_FUNCTION_9", tail=None, call=None):
        with tempfile.TemporaryDirectory() as path:
            root = Path(path)
            (root / "symbols.txt").write_text("10000020 00000010 T folded\n")
            first = call or tail or f"10000000: jal t0,10000010 <{body}>"
            (root / "all-disassembly.txt").write_text(
                f"10000000 <caller>:\n{first}\n\n"
                f"10000010 <{body}>:\n10000010: {instruction} {target}\n")
            linked.save_json(root / "routes.json", dict(routes={"test": dict(segments=["caller", "folded"])}))
            names = ["caller", body, "leaf"]
            frames = [dict(name=name, address=f"{0x10000000+16*i:x}", fixed_frame=size)
                      for i, (name, size) in enumerate(zip(names, [64, frame, 16]))]
            calls = [dict(name="caller", calls=[dict(name=names[1], target="0x10000010")])]
            if call:
                self.assertTrue(linked.outlined_call(first, frames[1]["address"]))
                for row in frames:
                    row.update(method="test", stack_adjustments=[])
                linked.save_json(root / "inspection.json", dict(frames=frames))
                (root / "firmware.elf").write_bytes(bytes(52))  # No literal-pool segments.
                calls = linked.resolved_calls(root)
            if tail:
                calls.clear()
            if instruction == "jalr":
                calls.append(dict(name=names[1], calls=[dict(name="indirect", target=None)]))
            class Config:
                def raw(self, key, default=None):
                    return str(root / "routes.json") if key == "linked.routes_source" else default
            rows, _ = linked.routes(Config(), root, dict(frames=frames, elf_sha256="test"), None, calls)
            return rows["test"]["total"]

    def test_nested_outline_wins_over_shorter_direct_edge(self):
        a, b = "OUTLINED_FUNCTION_1", "OUTLINED_FUNCTION_2"
        graph = {"root": {"leaf", a}, a: {"leaf", b}, b: {"leaf"}}
        frames = {a: {"fixed_frame": 16}, b: {"fixed_frame": 48}}
        self.assertEqual(linked.outlined_path("root", "leaf", graph, frames), [a, b])

    def test_long_outline_tail_overflow(self):
        for opcode in ("jr", "jalr"):
            tail = ("10000000: 00000317 auipc t1,0x0\n"
                    f"10000004: 01030067 {opcode} 16(t1) # 10000010 <OUTLINED_FUNCTION_9>")
            self.assertEqual(self.measure(tail=tail), 112)
            with self.assertRaises(ValueError):
                check("test", 112, self.measure(8192, tail=tail), 8192)

    def test_long_outline_call_overflow(self):
        call = ("10000000: 00000297 auipc t0,0x0\n"
                "10000004: 010282e7 jalr t0,16(t0) # 10000010 <OUTLINED_FUNCTION_9>")
        self.assertEqual(self.measure(call=call), 112)
        total = self.measure(8192, call=call)
        self.assertEqual(total, 8272)
        with self.assertRaises(ValueError):
            check("test", 112, total, 8192)
        for bad in ("jalr ra,16(t0)", "jalr t0,16(t1)", "jalr t0,32(t0)"):
            self.assertFalse(linked.outlined_call(call.replace("jalr t0,16(t0)", bad), "10000010"))

    def test_zero_displacement_outline_call(self):
        call = ("42228c56: 00120297 auipc t0,0x120\n"
                "42228c5a: 000282e7 jalr t0,t0 # 42348c56 <OUTLINED_FUNCTION_706>")
        self.assertTrue(linked.outlined_call(call, "42348c56"))
        for old, new in (("t0,t0", "t0,t1"), ("t0,t0", "ra,t0"),
                         ("0x120", "0x121"), ("42228c5a", "42228c5c")):
            self.assertFalse(linked.outlined_call(call.replace(old, new), "42348c56"))

    def test_inlined_record_requires_direct_decode(self):
        caller = "<xp_core::page::Reader>::string"
        record = "<xp_core::page::Reader>::record"
        decode = "xp_core::section::decode_detailed"
        chain = [caller, record, decode]
        calls = []
        functions = {caller: dict(calls=calls), decode: dict(address="10000020")}
        with self.assertRaisesRegex(linked.ConfigError, "Missing direct call"):
            bind_reader_record(chain, 1, functions)
        calls.append(dict(name=decode, target="0x10000030"))
        with self.assertRaisesRegex(linked.ConfigError, "Missing direct call"):
            bind_reader_record(chain, 1, functions)
        calls[0]["target"] = "0x10000020"
        calls.append(dict(name=record, target="0x10000010"))
        bind_reader_record(chain, 1, functions)
        self.assertEqual(chain, [caller, record, decode])
        calls.pop()
        bind_reader_record(chain, 1, functions)
        self.assertEqual(chain, [caller, decode])

    def test_dialog_lifetimes_follow_this_callers_edges(self):
        caller = "<xp_ffi::app::dialog::Target>::with_result::<closure>"
        exit_current = "<Application>::exit_current::<xp_ffi::app::App>"
        labels = ("r3-create-owner-allocate", "r3-native-library-DeleteBookByPath-owner",
                  "r3-native-library-RemoveRecentBook-owner")
        path = [DIALOG_CREATE, DIALOG_OWNER, "__rustc::__rust_alloc_zeroed",
                "<xp_ffi::InternalHeap as core::alloc::global::GlobalAlloc>::alloc", "heap_caps_malloc"]
        edges = set(zip(path, path[1:])) | {(caller, exit_current)}

        def bind(blocks, available):
            routes = {name: dict(segments=[DIALOG_CREATE, "heap_caps_malloc"]) for name in labels}
            routes["r3-exit-release"] = dict(segments=[caller, POP_RESULT, exit_current])
            dialog_lifetimes(routes, blocks, {}, lambda a, b: self.assertIn((a, b), available))
            return routes

        old = bind({DIALOG_CREATE: "<alloc::alloc::alloc_zeroed>", caller: f"<{POP_RESULT}>"}, set())
        self.assertIn(POP_RESULT, old["r3-exit-release"]["segments"])
        blocks = {DIALOG_CREATE: f"<{DIALOG_OWNER}>", caller: f"<{exit_current}>"}
        routes = bind(blocks, edges)
        for label in labels:
            self.assertEqual(routes[label]["segments"], path)
        self.assertEqual(routes["r3-exit-release"]["segments"], [caller, exit_current])
        for missing in edges:
            with self.subTest(missing=missing), self.assertRaises(AssertionError):
                bind(blocks, edges - {missing})

    def test_result_dispatch_standalone(self):
        functions = {
            POP_RESULT: dict(calls=[dict(name=DELIVER, target="0x10000020")]),
            DELIVER: dict(address="10000020", calls=[dict(name=CHILD_RESULT, target="0x10000040")]),
            CHILD_RESULT: dict(address="10000040"),
        }
        self.assertEqual(result_path(functions), [POP_RESULT, DELIVER])
        functions[POP_RESULT]["calls"].clear()
        with self.assertRaisesRegex(linked.ConfigError, "Missing result dispatch"):
            result_path(functions)

    def test_inlined_result_dispatch_requires_child_edge_in_pop(self):
        edge = dict(name=CHILD_RESULT, target="0x10000040")
        functions = {POP_RESULT: dict(calls=[edge]), CHILD_RESULT: dict(address="10000040")}
        self.assertEqual(result_path(functions), [POP_RESULT])
        for target in ("0x10000030", None):
            edge["target"] = target
            with self.assertRaisesRegex(linked.ConfigError, "Missing result dispatch"):
                result_path(functions)

    def test_omitted_helper_frame(self):
        # The input specifies caller -> leaf. The linked helper must still count.
        self.assertEqual(self.measure(body="helper"), 112)
        with self.assertRaises(ValueError):
            check("test", 80, self.measure(8192, body="helper"), 8192)

    def test_missing_setter_effect(self):
        bind = """0ffffffc: 200005b7 lui a1,0x20000
10000000: 01058593 addi a1,a1,16 # 20000010 <stream>
10000004: a011 j 10000008 <binder+0x8>
10000006: 4581 li a1,0
10000008: 30000637 lui a2,0x30000
1000000c: 00060613 addi a2,a2,0 # 30000000 <slots>
10000010: ca48 sw a0,20(a2)
10000012: ce0c sw a1,24(a2)"""
        self.assertEqual(inline_binding(bind, "stream")[:2], ("30000000", "24"))
        with self.assertRaises(AssertionError):
            inline_binding(bind.replace("sw a1", "sw a0"), "stream")

    def test_folded_tail(self):
        self.assertEqual(self.measure(), 112)

    def test_overflow(self):
        with self.assertRaises(ValueError):
            check("test", 112, self.measure(8192), 8192)

    def test_missing_edge(self):
        with self.assertRaises(linked.ConfigError):
            self.measure(target="10000030 <different>")

    def test_unknown_indirect(self):
        with self.assertRaises(linked.ConfigError):
            self.measure(target="a5", instruction="jalr")

    def test_inherited_sleep_cannot_grow(self):
        for name in OVERRUN:
            check(name, 8384, 8384, 8192)
            with self.assertRaises(ValueError):
                check(name, 8384, 8385, 8192)
        with self.assertRaises(ValueError):
            check("other loop", 8384, 8384, 8192)

    def test_reserve(self):
        check("test", 112, 5856, 6656)
        with self.assertRaises(ValueError):
            check("test", 112, 5857, 6656)
        for name, before in KEYBOARD.items():
            check(name, before, 6656, 6656)
            with self.assertRaises(ValueError):
                check(name, before, 6657, 6656)


if __name__ == "__main__":
    unittest.main()
