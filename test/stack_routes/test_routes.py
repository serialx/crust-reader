"""Small synthetic linked images exercise the production edge and budget checks."""

import ast
import struct
import tempfile
import unittest
from collections import defaultdict
from pathlib import Path
from unittest.mock import patch

import platform_names
import budgets
import display_routes
import linked
import wifi_suffix
from epub_book import book_drops
import popup_layer as popups
import replay
import rust_sleep
from graph_inventory import png_read_thunk
from current import CHILD_RESULT, DELIVER, POP_RESULT, bind_reader_record, result_path, slot_call
from overlay_rebind import DIALOG_CREATE, DIALOG_OWNER, dialog_lifetimes, inline_binding
from budgets import check, KEYBOARD, OVERRUN, replay_alias, replay_budgets
import replay_owners as owners
import resident_decode
from replay_paths import TOAST_CAPTURE


class SleepGlue(unittest.TestCase):
    def test_nested_glue_keeps_live_frames_and_stable_name(self):
        outer, inner = ("core::ptr::drop_glue::<" + t + ">" for t in ("Option<Item>", "Item"))
        graph = {"caller": {outer}, outer: {inner}, inner: {outer, "end", "unrelated"}}
        costs = {("caller", outer): 48, (outer, inner): 0, (inner, "end"): 16}
        def paths():
            return list(rust_sleep.steps(["caller"], graph, {}, lambda n: n == "end",
                                         lambda a, b: costs[a, b]))
        path = ["caller", outer, inner, "end"]
        self.assertEqual(paths(), [path])
        self.assertEqual(rust_sleep.branch(path), "caller/end")
        graph["caller"].add("end")
        costs["caller", "end"] = 48
        self.assertEqual(paths(), [path])
        # A restored caller can make the direct call the more expensive one.
        costs["caller", outer] = 0
        self.assertEqual(paths(), [["caller", "end"]])

    def test_dead_glue_does_not_open_unrelated_subtrees(self):
        glue = "core::ptr::drop_glue::<Other>"
        graph = {"caller": {glue}, glue: {"helper"}, "helper": {"end"}}
        self.assertEqual(list(rust_sleep.steps(["caller"], graph, {}, lambda n: n == "end", None)), [])

    def test_cached_close_requires_both_labels_and_all_endings(self):
        rows = {}
        for prefix in ("overlay", "cover fails -> overlay"):
            start = prefix + "/a/<bands::Artwork>::cached/<card::File>::finish/"
            rows[start + "callback"] = {"entry": {}}
            rows[start + "callback/HalFile::close()"] = {"returning": {}, "fatal": {}}
            rows[start + "xp_native_sleep_png_drop/HalFile::operator=(HalFile&&)"] = {"returning": {}, "fatal": {}}
            rows[start + "xp_native_sleep_png_drop/operator delete(void*, unsigned int)"] = {"returning": {}}
        rust_sleep.check_cached_close(rows, "callback")
        with self.assertRaisesRegex(AssertionError, "cover fails -> overlay"):
            rust_sleep.check_cached_close({k: v for k, v in rows.items() if k.startswith("overlay/")}, "callback")
        del rows[start + "callback/HalFile::close()"]["fatal"]
        with self.assertRaisesRegex(AssertionError, "fatal"):
            rust_sleep.check_cached_close(rows, "callback")


class DisplayRoutes(unittest.TestCase):
    """A smaller direct path survives every missing controller edge."""

    @staticmethod
    def code(*ops):
        return "".join(f"{i:x}: 0000 {op}\n" for i, op in enumerate(ops))

    def setUp(self):
        d = display_routes
        self.direct = {}
        self.frames = {}
        self.proofs = []
        self.home = d.UC + "execute_home_source" + d.BUS
        self.frame = d.UC + "frame_plane" + d.BUS
        self.gray = d.UC + "gray_base" + d.BUS
        self.write = d.SSD + "write_frame" + d.BUS
        self.resident = d.SSD + "write_resident" + d.BUS
        self.upload = d.X3 + "upload_bw" + d.BUS
        self.start = d.X3 + "start_bw" + d.BUS

        def chain(*nodes):
            for n in nodes:
                self.direct.setdefault(n, set())
                self.frames[n] = 16
            for a, b in zip(nodes, nodes[1:]):
                self.direct[a].add(b)

        chain(d.UPLOAD, d.EXECUTE, d.X3 + "gray_base", d.X3 + "display", d.X3 + "finish_bw", self.upload, d.PLANE)
        chain(self.upload, d.PAINT)
        chain(d.EXECUTE, d.PLANE)
        chain(d.EXECUTE, self.start, d.PLANE)
        chain(d.UPLOAD, self.home, self.gray, d.UC + "display", d.UC + "display_finish", self.frame)
        chain(d.UPLOAD, d.SSD + "display_frame", d.SSD + "sync_frame", self.write, self.resident)
        chain(d.UPLOAD, self.resident)
        x4 = "<xp_display::ultrachip::x4::X4>::"
        bands = "<xp_display::ultrachip::x4::bands::Bands"
        chain(d.UPLOAD, x4 + "gray_base", x4 + "display", x4 + "transition", x4 + "start_transition",
              x4 + "stream", bands + "::send", bands + "::render", d.BANDS)
        self.frames[d.PLANE] = 64
        self.functions = {n: {"address": addr} for n, addr in (
            (d.PLANE, "1000"), (d.PAINT, "2020"), (d.SOURCE + "rows", "2040"), (self.resident, "3000"))}
        plane = self.code("lui a3,0x2", "addi a3,a3,32", "mv a0,s7", "mv a1,s3", "mv a2,s5", "jal 1000")
        table = ("lui a1,0x4", "addi a1,a1,8")
        self.blocks = {
            d.PLANE: self.code("mv s2,a3", "jalr s2"),
            self.upload: plane, self.start: plane, d.EXECUTE: plane * 2,
            self.home: self.code(*table, "li a2,1", "sw a1,24(sp)"),
            self.frame: self.code("lw s10,4(a4)", "lw s2,16(s10)", "jalr s2", "lw a4,16(s10)", "jalr a4",
                                  "lw s2,16(s10)", "jalr s2"),
            self.gray: self.code("mv s3,a2", "lw s6,4(s3)", "lw s6,16(s6)", "jalr s6"),
            d.UPLOAD: self.code("mv s8,a3", *table, "li s3,1", "sw s8,48(sp)", "sw a1,52(sp)",
                                *(("lui a5,0x4", "addi a5,a5,8", "jal 3000") * 4)),
            self.write: self.code("lw a5,4(a3)", "jal 3000", "lw s11,4(a3)", "lw a4,16(s11)", "jalr a4"),
            self.resident: self.code("mv s11,a5", "lw a4,16(s11)", "jalr a4"),
            d.BANDS: self.code("lw a0,8(a0)", "lw a6,0(a0)", "jalr a6"),
        }
        self.traces = {
            self.frame: [("2", [], [d.RESIDENT]), ("4", [], ["uc8253.rs:275"]), ("6", [], [d.RESIDENT])],
            self.gray: [("3", [], [d.RESIDENT])],
            self.write: [("4", [], ["ssd1677.rs:538"])],
            self.resident: [("2", [], ["ssd1677.rs:574"])],
            d.BANDS: [("2", [], ["display/uc8179.rs:251"])],
        }

        # One ELF32 load segment with the trait object table at 0x4008.
        self.elf = bytearray(112)
        struct.pack_into("<I", self.elf, 28, 52)
        struct.pack_into("<HH", self.elf, 42, 32, 1)
        struct.pack_into("<8I", self.elf, 52, 1, 84, 0x4000, 0, 28, 28, 4, 4)
        struct.pack_into("<5I", self.elf, 92, 0, 24, 4, 0x2040, 0x2020)

    def paths(self):
        def bind(*args):
            self.proofs.append(args)
        size = replay.costs(self.frames, set())
        return display_routes.controllers(self.direct, self.blocks, self.traces, self.functions, self.elf,
                                          display_routes.PAINT, bind, replay.longest_direct(self.direct, size), size)

    def test_unknown_vtable_target_and_missing_gray_hop_fail(self):
        self.elf[108] ^= 1
        with self.assertRaisesRegex(linked.ConfigError, "paint vtable"):
            self.paths()
        to = replay.longest_direct({"gray": {"refresh"}, "refresh": set()}, len)
        with self.assertRaisesRegex(linked.ConfigError, "Missing direct hop"):
            to("gray", "refresh", "renderer")
        with self.assertRaisesRegex(linked.ConfigError, "Missing direct path"):
            to("gray", "absent")

    def test_indirect_plane_matches_direct_and_beats_the_shortcut(self):
        d = display_routes
        winner, paths = self.paths()
        self.assertEqual(winner[-2:], (d.PLANE, d.PAINT))
        self.assertEqual(paths[d.PLANE]["total"], paths["direct"]["total"] + 64)
        self.assertIn((d.PLANE, d.PAINT, d.RESIDENT, ["1"]), self.proofs)
        self.direct[d.PLANE].add(d.PAINT)
        self.blocks[d.PLANE] = self.code("jal 2020")
        self.assertEqual(self.paths()[0], winner)
        for deeper in (self.frame, self.resident):
            with self.subTest(deeper=deeper):
                self.frames[deeper] = 224
                self.assertEqual(self.paths()[0][-2], deeper)
                self.frames[deeper] = 16

    def test_register_allocation_does_not_change_the_paint_paths(self):
        d = display_routes
        expected = self.paths()
        self.blocks[d.PLANE] = self.code("mv s9,a3", "jalr s9")
        self.blocks[self.gray] = self.code("mv s4,a2", "lw s9,4(s4)", "lw s5,16(s9)", "jalr s5")
        self.blocks[self.frame] = self.blocks[self.frame].replace("s10", "s8").replace("s2", "s4")
        self.blocks[d.UPLOAD] = self.blocks[d.UPLOAD].replace("s8", "s10").replace("a1", "t3").replace("s3", "s4")
        self.blocks[self.write] = self.blocks[self.write].replace("s11", "s3").replace("a4", "t2")
        self.assertEqual(self.paths(), expected)

    def test_paint_requires_one_reaching_definition_and_no_call_clobber(self):
        d = display_routes
        for code in (self.code("mv s4,a3", "beqz a0,3", "mv s4,a2", "jalr s4"),
                     self.code("mv t2,a3", "jal 2000", "jalr t2")):
            with self.subTest(code=code), self.assertRaisesRegex(linked.ConfigError, "UC8279 plane paint"):
                self.blocks[d.PLANE] = code
                self.paths()

    def test_gray_paint_through_s7_requires_the_same_frame_and_slot(self):
        d = display_routes
        expected = self.paths()[1][self.gray]
        self.proofs.clear()
        code = self.code("mv s1,a2", "lw s7,4(s1)", "lw s7,16(s7)", "jalr s7")
        self.blocks[self.gray] = code
        self.assertEqual(self.paths()[1][self.gray], expected)
        self.assertIn((self.gray, d.PAINT, d.RESIDENT, ["3"]), self.proofs)
        for old, new in (("s1,a2", "s1,a3"), ("4(s1)", "4(s3)"), ("16(s7)", "12(s7)"), ("jalr s7", "jalr s6")):
            with self.subTest(old=old), self.assertRaisesRegex(linked.ConfigError, "paint"):
                self.blocks[self.gray] = code.replace(old, new)
                self.paths()

    def test_ssd_frame_stores_the_source_and_table_together(self):
        d = display_routes
        expected = self.paths()[1][self.write]
        code = self.blocks[d.UPLOAD].replace("s8", "s7").replace("52(sp)", "56(sp)").replace("48(sp)", "52(sp)")
        self.blocks[d.UPLOAD] = code
        self.assertEqual(self.paths()[1][self.write], expected)
        for old, new in (("s7,a3", "s8,a3"), ("s7,52", "s9,52"), ("56(sp)", "60(sp)"),
                         ("s7,a3", "s7,a3\n10: 0000 mv s7,a1")):
            with self.subTest(old=old), self.assertRaisesRegex(linked.ConfigError, "paint vtable"):
                self.blocks[d.UPLOAD] = code.replace(old, new)
                self.paths()

    def test_no_plane_call_fails_even_with_a_direct_shortcut(self):
        self.blocks[display_routes.PLANE] = self.code("mv s2,a3")
        with self.assertRaisesRegex(linked.ConfigError, "UC8279 plane paint"):
            self.paths()

    def test_lost_hop_or_wrong_callback_fails_even_on_losing_controllers(self):
        for n, old, new in ((self.start, "a3,a3,32", "a3,a3,64"), (self.frame, "16(s10)", "12(s10)"),
                            (self.resident, "jalr a4", "jalr a5"), (self.write, "16(s11)", "12(s11)"),
                            (self.gray, "s6,4(s3)", "s6,0(s3)")):
            with self.subTest(n=n), patch.dict(self.blocks, {n: self.blocks[n].replace(old, new)}):
                with self.assertRaisesRegex(linked.ConfigError, "paint"):
                    self.paths()
        self.direct[self.home].add(self.frame)
        self.direct[self.gray].clear()
        with self.assertRaisesRegex(linked.ConfigError, "Missing direct hop"):
            self.paths()


class PlatformNames(unittest.TestCase):
    def test_only_migrated_callers_leave_the_buffer_table(self):
        reserve = "<xp_ffi::app::epub::children::commands::Commands>::reserve"
        routes = {"owner": dict(segments=[reserve, platform_names.REQUEST, "malloc"]),
                  "other": dict(segments=["other", platform_names.REQUEST, "malloc"])}
        edges = [dict(caller="other", callee=platform_names.UNLOCK)]
        platform_names.bind(routes, edges)
        self.assertEqual(routes["owner"]["segments"], [reserve, platform_names.BUFFER_ALLOCATE, "malloc"])
        self.assertEqual(routes["other"]["segments"], ["other", platform_names.REQUEST, "malloc"])
        self.assertEqual(edges[0]["callee"], "xp_platform_render_unlock")
        self.assertEqual(edges[0]["logical_target"], platform_names.UNLOCK)
        self.assertEqual(platform_names.current(platform_names.UNLOCK + ".copy"), platform_names.UNLOCK + ".copy")


class LoadedFont(unittest.TestCase):
    render = "xp_ffi::page_render::render::<xp_ffi::page_render::direct::Direct>"
    page = "xp_core::page::render::page::<xp_ffi::page_render::Renderer<xp_ffi::page_render::direct::Direct>>"

    def bind(self, calls):
        def edge(a, b):
            linked.require((a, b) in calls, "missing font edge")
            return a, b

        steps = ["painter", "paint", "font", "ensure"]
        linked_names = {self.render: dict(calls=[dict(name=b) for a, b in calls if a == self.render])}
        proof = linked.bind_loaded_font(steps, 3, "painter", linked_names, edge)
        return steps, proof

    def test_page_frame_tracks_the_linked_calls(self):
        for middle in ([], [self.page]):
            path = ["painter", self.render, *middle, "ensure"]
            calls = list(zip(path, path[1:]))
            with self.subTest(path=path):
                self.assertEqual(self.bind(calls), (path, calls))
                for i in range(len(calls)):
                    with self.assertRaisesRegex(linked.ConfigError, "missing font edge"):
                        self.bind(calls[:i] + calls[i+1:])


class WifiSuffix(unittest.TestCase):
    def test_only_linked_entries_count(self):
        entry = "xp_native_sd_file_open"
        prefixes = {key: dict(frames=[dict(name=entry)]) for key in ("wifi", "wifi_measure")}
        targets = [wifi_suffix.OPEN, wifi_suffix.SIZE]
        members = {target: [dict(frame=16)] for target in targets}
        wifi_suffix.check_entry(prefixes, members, {entry: targets})
        for target in targets:
            stale = dict(members)
            stale["HalStorage::openFileForRead"] = stale.pop(target)
            with self.subTest(target=target), self.assertRaisesRegex(linked.ConfigError, target.split("(")[0]):
                wifi_suffix.check_entry(prefixes, stale, {entry: targets})
        for missing in ([], targets[:1], targets + ["indirect"]):
            with self.assertRaisesRegex(linked.ConfigError, "font open and size"):
                wifi_suffix.check_entry(prefixes, members, {entry: missing})

    def test_wifi_prefix_and_render_reserve(self):
        self.assertEqual([r[2] for r in wifi_suffix.ceilings(4720, 10240)], [7504, 7552])
        with self.assertRaisesRegex(linked.ConfigError, "prefix limit"):
            list(wifi_suffix.ceilings(3408, 10240))
        with self.assertRaisesRegex(linked.ConfigError, "reserve"):
            list(wifi_suffix.ceilings(4720, 7552 + 1535))

    def test_only_creation_is_excluded(self):
        def node(name, frame, *calls):
            return dict(name=name, frame=frame, callees=calls, shared_capsule=None)

        physical = dict(C_fatal=3408, functions=[
            node(wifi_suffix.OPEN, 96, wifi_suffix.LFN),
            node(wifi_suffix.LFN, 96, wifi_suffix.CREATE, "cmpName"),
            node(wifi_suffix.CREATE, 112, "send"),
            node("cmpName", 96, "send"),
            node("send", 560, "__stack_chk_fail"),
            node("FsBaseFile::fileSize() const", 0),
        ])
        total, members = wifi_suffix.physical_bound(physical)
        self.assertEqual(total, 3408 + 96 * 3 + 560)
        self.assertIn("send", members)
        self.assertNotIn(wifi_suffix.CREATE, members)

    def test_changed_open_flag_needs_review(self):
        bodies = "".join(f"42000000 <{name}>:\n42000000: 4681 li a3,0\n\n" for name in wifi_suffix.FLAGS)
        proof = wifi_suffix.flag_proof(bodies)
        self.assertEqual(proof, wifi_suffix.flag_proof(bodies.replace("42000000", "42000100")))
        self.assertNotEqual(proof, wifi_suffix.flag_proof(bodies.replace("a3,0", "a3,512", 1)))


class Toolchain(unittest.TestCase):
    def test_every_tool_must_match(self):
        def answer(prefix, name, option):
            if option == "--version":
                return f"GNU {name} (test) 1.0\n"
            return "supported targets: elf32-littleriscv elf64-littleriscv"

        with patch.object(linked, "_tool", side_effect=answer):
            linked.check_tools("riscv32-esp-elf-")
        for tool, option, bad in (("addr2line", "--help", "elf32-xtensa-le"),
                                  ("readelf", "--version", "GNU readelf (test) 2.0"),
                                  ("nm", "--version", "GNU size (test) 1.0")):
            def changed(prefix, name, flag):
                return bad if (name, flag) == (tool, option) else answer(prefix, name, flag)

            with self.subTest(tool=tool), patch.object(linked, "_tool", side_effect=changed):
                with self.assertRaisesRegex(linked.ConfigError, "test-" + tool):
                    linked.check_tools("test-")
        with patch.object(linked, "_tool", side_effect=FileNotFoundError()):
            with self.assertRaisesRegex(linked.ConfigError, "Cannot run missing-objdump"):
                linked.check_tools("missing-")


class BookDropTest(unittest.TestCase):
    def test_separate_reader(self):
        linked = {"box": {"calls": [{"name": "reader"}]}, "reader": {"calls": [{"name": "cache"}]}}
        self.assertEqual(book_drops(linked, "box", "reader", "cache"), ["box", "reader"])

    def test_inlined_reader(self):
        linked = {"box": {"calls": [{"name": "metadata"}, {"name": "cache"}]}}
        self.assertEqual(book_drops(linked, "box", "reader", "cache"), ["box"])

    def test_missing_cache_call(self):
        linked = {"box": {"calls": [{"name": "metadata"}]}}
        with self.assertRaisesRegex(ValueError, "direct box -> cache"):
            book_drops(linked, "box", "reader", "cache")


def check_named_limit(test, rows, row, target, name):
    limit = budgets.IN_MEMORY[row["task"]]
    for limits in (budgets.IN_MEMORY, budgets.ALL):
        with test.subTest(name=name, limits=limits):
            at_limit = dict(row, total=limit, targets={target: dict(total=limit)})
            used, failures = replay_budgets(rows + [at_limit], limits)
            test.assertEqual(failures, [])
            test.assertEqual(used[name], dict(total=limit, ceiling=limit))
            fault = dict(row, total=limit + 16, targets={target: dict(total=limit + 16)})
            test.assertEqual(replay_budgets(rows + [fault], limits)[1],
                             [("replay/" + name, limit + 16, limit)])


class ReplayBudgets(unittest.TestCase):
    def setUp(self):
        capture = popups.CAPTURE
        section = [owners.EPUB + "book_initial_section", owners.EPUB + "book_popup", capture]
        option = [owners.TEXT_POPUP, owners.OPTION, popups.ABOVE]
        self.rows = [
            dict(task="render", prefix=section, total=5872, targets={"xp_splash_replay": dict(total=5872)}),
            dict(task="render", prefix=option, total=5936, targets={"xp_text_settings_replay": dict(total=5936)}),
        ]

    def test_named_routes_use_the_in_memory_limits(self):
        self.assertEqual(len(budgets.LOOP), 56)
        self.assertEqual(set(budgets.LOOP.values()), {7392})
        self.assertEqual(len(budgets.RENDER), 11)
        self.assertEqual(set(budgets.RENDER.values()), {6112})
        self.assertEqual(budgets.COMBINED, {"d1-transfer-nonselection-noop": 7728})

    def test_each_ceiling_rejects_one_more_frame(self):
        used, failures = replay_budgets(self.rows, budgets.ALL)
        self.assertEqual(failures, [])
        self.assertEqual(len(used), 2)
        for row in self.rows:
            for target in row["targets"]:
                check_named_limit(self, self.rows, row, target, row["task"] + "/" + target)

    def test_permanent_ceilings_allow_smaller_routes(self):
        for row in self.rows:
            for value in row["targets"].values():
                value["total"] = 5840
        self.assertEqual(replay_budgets(self.rows, budgets.ALL)[1], [])

    def test_direct_section_start_has_its_own_name_and_no_alias(self):
        path = ["wrapper", "trampoline", "loop", "xp_app_render", owners.EPUB + "render",
                budgets.SECTION_START, *self.rows[0]["prefix"][1:]]
        target = "xp_splash_replay"
        limit = budgets.IN_MEMORY["render"]
        row = dict(task="render", prefix=path, total=limit, targets={target: dict(total=limit)})
        self.assertFalse(replay_alias("section-open-render-prefix", row))
        check_named_limit(self, self.rows, row, target, "render/" + budgets.STARTUP)
        path.insert(5, "other")
        row["targets"][target]["total"] = 7376
        self.assertEqual(replay_budgets(self.rows + [row], budgets.ALL)[1],
                         [("replay/render/" + target, 7376, 7360)])

    def test_physical_reserve_even_if_named_ceiling_is_too_high(self):
        from unittest.mock import patch
        self.assertEqual(budgets.RENDER_LIMIT, 8704)
        target = "xp_splash_replay"
        with patch.dict(budgets.RENDER, {target: 8720}):
            self.rows[0]["targets"][target]["total"] = 8720
            self.assertEqual(replay_budgets(self.rows, budgets.ALL)[1],
                             [("replay/render/" + target, 8720, 8704)])

    def test_ordinary_limits_of_both_conditions(self):
        for limits, loop, render in ((budgets.IN_MEMORY, 7392, 6112), (budgets.ALL, 8512, 7360)):
            for task, limit in (("loop", loop), ("render", render)):
                with self.subTest(task=task, limit=limit):
                    row = dict(task=task, prefix=["other"], targets={"xp_new_replay": dict(total=limit)}, total=limit)
                    self.assertEqual(replay_budgets([row], limits)[1], [])
                    self.assertEqual(budgets.combined_budgets(dict(new=0), [row], limits), [])
                    row["targets"]["xp_new_replay"]["total"] = row["total"] = limit + 16
                    self.assertEqual(replay_budgets([row], limits)[1],
                                     [("replay/" + task + "/xp_new_replay", limit + 16, limit)])
                    self.assertEqual(budgets.combined_budgets(dict(new=0), [row], limits),
                                     [("combined/new", limit + 16, limit)])
                    text = dict(task=task, recorded=0, total=limit + 16, chain=["xp_ffi::app::x"])
                    self.assertEqual(budgets.text_budgets(dict(new=text), limits, {})[1],
                                     [("text/new", 0, limit + 16, limit)])

    def test_combined_routes_keep_their_named_limits(self):
        """One join has a ceiling. The keyboard and the BMP log keep the limits of rulings 205 and 206."""
        self.assertEqual(budgets.COMBINED, {"d1-transfer-nonselection-noop": 7728})
        keyboard, overrun = sorted(KEYBOARD)[0], sorted(OVERRUN)[0]
        for name, task, limit in (("d1-transfer-nonselection-noop", "loop", 7728), (keyboard, "render", 6656),
                                  (overrun, "loop", 8384), ("d1-transfer-child-exit", "loop", 8512)):
            for total, failed in ((limit, []), (limit + 16, [("combined/" + name, limit + 16, limit)])):
                with self.subTest(name=name, total=total):
                    row = dict(task=task, prefix=["other"], targets={"x": dict(total=total)}, total=total)
                    self.assertEqual(budgets.combined_budgets({name: 0}, [row], budgets.ALL), failed)

    def test_a_named_alias_is_charged_once(self):
        row = dict(self.rows[1], total=5936)
        ordinary = dict(budgets.ALL, render=5920)
        self.assertEqual(budgets.combined_budgets({"native-textsettings-reject": 0}, [row], ordinary), [])
        self.assertEqual(budgets.combined_budgets({"other": 0}, [row], ordinary), [("combined/other", 5936, 5920)])

    def test_each_named_bound_records_its_condition(self):
        names = {"loop/" + n for n in budgets.LOOP} | {"render/" + n for n in budgets.RENDER}
        self.assertEqual(len(names), 67)
        self.assertEqual(budgets.CONDITIONS.keys(), names | {"combined/" + n for n in budgets.COMBINED})
        tails = [dict(chain=c) for c in (["glyph"], ["HalStorage::openFontFile(x)"], ["xp_shape_visual"])]
        rows = [dict(self.rows[0], targets={"xp_splash_replay": dict(total=total, tail=tail)})
                for tail, total in enumerate((5000, 7000, 6000))]
        peaks = budgets.named_conditions(rows, tails, {"d1-transfer-nonselection-noop": dict(replay=2)})
        self.assertEqual({name: peak[0]["condition"] for name, peak in peaks.items()},
                         {"render/xp_splash_replay": "card font file opened",
                          "combined/d1-transfer-nonselection-noop": "Indic text"})
        self.assertEqual(budgets.condition(tails[0]["chain"]), "card font in memory")
        # The third condition wins over the book file that it opens.
        self.assertEqual(resident_decode.IMAGE_STREAM, budgets.BOOK_PICTURE)
        self.assertEqual(budgets.condition([budgets.BOOK_PICTURE, "HalStorage::openFileForRead(x)"]),
                         "picture read from the book again")

    def combined_peaks(self, totals):
        name = "d1-transfer-nonselection-noop"
        tails = [dict(chain=c) for c in ([budgets.BOOK_PICTURE], ["xp_shape_visual"], ["glyph"])]
        recorded = {name: dict(task="loop", chain=["loopTask(void*)", "site"], total=672)}
        # The first two dispatches share a prefix. The third matches the ending.
        routes = [dict(task="loop", prefix=["vPortTaskWrapper", "loopTask(void*)", "site", str(i)],
                       dispatch_depth=2 if i < 2 else 4, total=n, targets={"test": dict(total=n, tail=i)})
                  for i, n in enumerate(totals)]
        joined = replay.matched_totals(recorded, routes)
        peaks = budgets.named_conditions(routes, tails, joined)
        self.assertEqual(list(peaks), ["combined/" + name])
        limits = budgets.combined_budgets({name: joined[name]["replay"]}, routes, budgets.ALL)
        # The synthetic second row is the pin, independent of the latest firmware link.
        with patch.dict(budgets.CONDITIONS, {"combined/" + name: "Indic text"}):
            return peaks["combined/" + name], budgets.check_conditions(peaks)[1], limits

    def test_pinned_condition_among_equal_maxima(self):
        rows, failures, limits = self.combined_peaks([7552, 7552, 7536])
        self.assertEqual([r["row"] for r in rows], [0, 1])
        self.assertEqual([r["condition"] for r in rows], ["picture read from the book again", "Indic text"])
        self.assertEqual((failures, limits), ([], []))

    def test_pinned_condition_below_maximum(self):
        rows, failures, limits = self.combined_peaks([7552, 7536, 7520])
        self.assertEqual([r["row"] for r in rows], [0])
        self.assertEqual(failures, [("combined/d1-transfer-nonselection-noop condition",
                                     ["picture read from the book again"], "Indic text")])
        self.assertEqual(limits, [])

    def test_over_limit_even_when_pinned_condition_ties(self):
        _, failures, limits = self.combined_peaks([7744, 7744, 7536])
        self.assertEqual(failures, [])
        self.assertEqual(limits, [("combined/d1-transfer-nonselection-noop", 7744, 7728)])

    def test_tie_without_pinned_condition(self):
        rows, failures, limits = self.combined_peaks([7552, 7536, 7552])
        self.assertEqual([r["row"] for r in rows], [0, 2])
        self.assertEqual(failures, [("combined/d1-transfer-nonselection-noop condition",
                                     ["card font in memory", "picture read from the book again"], "Indic text")])
        self.assertEqual(limits, [])

    def test_named_maximum_cannot_hide_another_caller(self):
        for row in self.rows:
            for target in row["targets"]:
                task = row["task"]
                limit = budgets.ALL[task]
                other = dict(task=task, prefix=["other"], targets={target: dict(total=limit + 16)})
                with self.subTest(task=task, target=target):
                    self.assertEqual(replay_budgets(self.rows + [other], budgets.ALL)[1],
                                     [("replay/" + task + "/" + target, limit + 16, limit)])

    def test_alias_requires_the_matching_popup_and_winning_target(self):
        for label, row in zip(("section-open-render-prefix", "native-textsettings-reject"), self.rows):
            self.assertTrue(replay_alias(label, row))
            self.assertFalse(replay_alias("other", row))
            self.assertFalse(replay_alias(label, dict(row, prefix=["other"])))
            self.assertFalse(replay_alias(label, dict(row, total=row["total"] + 16)))


class JoinedReplayBudgets(unittest.TestCase):
    # Linked X3 maxima after the list header frame cut, 23 Dec 2026.
    cases = (
        ("loop", budgets.WIFI_POLL, "xp_menu_replay", "", 6944),
        ("loop", budgets.WIFI_POLL, "xp_update_replay", "", 6832),
        ("render", budgets.SETTINGS_OPTION, "xp_recorded_list_replay", "", 5632),
        ("loop", budgets.WIFI_POLL, "xp_transfer_replay", "", 6864),
        ("loop", budgets.WIFI_POLL, "xp_catalog_replay", "", 6976),
        ("loop", budgets.WIFI_POLL, "xp_hub_replay", "", 7024),
        ("loop", budgets.WIFI_POLL, "xp_ko_settings_replay", "", 6976),
        ("loop", budgets.WIFI_POLL, "xp_manual_sync_replay", "", 7024),
        ("loop", budgets.WIFI_POLL, "xp_opds_replay", "", 7024),
        ("loop", budgets.WIFI_POLL, "xp_plugin_catalog_replay", "", 7040),
    ) + tuple(
        (task, prefix, target, name[len(target):], peak)
        for ((task, prefix, target), name), peak in zip(budgets.JOINED.items(), (
            # Transfer return and exit, in the order in replay_paths.py.
            6624, 6608, 6624, 6640, 6624, 6608, 6640, 6624, 6592, 6656, 6640, 6624, 6608, 6592,
            7024, 6592, 6656, 6640, 6992, 6880, 6848, 6592, 6624, 6608, 6592, 6944, 6592, 6912,
            6592, 6912, 6880, 6592, 6624, 6608, 6592, 6944, 6592, 6912, 6592,
            # Manual sync, Home covers, Editor return and option popups.
            7056, 6912, 6976, 6944, 6976,
            5808, 5968, 5904, 6064, 5920,
            6592, 6592, 6608, 5840, 5824,
        ), strict=True)
    )

    def test_transfer_aliases_charge_only_the_named_continuation(self):
        for label, peak in (("d1-transfer-nonselection-noop", 6944), ("d1-transfer-child-exit", 6592)):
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
        used, failures = replay_budgets(self.rows, budgets.ALL)
        self.assertEqual(failures, [])
        self.assertEqual(len(self.cases), 9 + 1 + 39 + 5 + 5 + 3 + 2)
        self.assertEqual(len(used), len(self.cases))
        for row, (task, _, target, suffix, peak) in zip(self.rows, self.cases):
            name = task + "/" + target + suffix
            self.assertEqual(used[name], dict(total=peak, ceiling=budgets.IN_MEMORY[task]))
            check_named_limit(self, self.rows, row, target, name)

    def test_unwound_toasts_have_no_ceiling(self):
        sleep = (owners.BEFORE_SLEEP, *TOAST_CAPTURE)
        for path, target in ((sleep, "xp_qr_replay"), (sleep, "xp_menu_replay"), (sleep, "xp_home_replay"),
                             (budgets.WIFI_POLL, "xp_wifi_replay"), (budgets.WIFI_POLL, "xp_recorded_list_replay")):
            for total, failed in ((8512, []), (8528, [("replay/loop/" + target, 8528, 8512)])):
                with self.subTest(path=path[0], target=target, total=total):
                    row = dict(task="loop", prefix=list(path), targets={target: dict(total=total)})
                    self.assertEqual(replay_budgets(self.rows + [row], budgets.ALL)[1], failed)

    def test_new_caller_or_target_keeps_ordinary_limit(self):
        for task, path, target, _, _ in self.cases:
            limit = budgets.ALL[task]
            other_task = "render" if task == "loop" else "loop"
            self.assertIsNone(budgets.replay_route(dict(task=other_task, prefix=list(path)), target))
            changed = [*path[:-1], "other", path[-1]]
            for prefix, export in ((changed, target), (list(path), "xp_new_replay")):
                with self.subTest(task=task, target=export, prefix=prefix):
                    fault = dict(task=task, prefix=prefix, targets={export: dict(total=limit + 16)})
                    self.assertEqual(replay_budgets(self.rows + [fault], budgets.ALL)[1],
                                     [("replay/" + task + "/" + export, limit + 16, limit)])


class SharedDetachFixture:
    drop = "<xp_ffi::app::scene::shown::Frame as core::ops::drop::Drop>::drop"
    layers = "<xp_ffi::app::scene::list::layers::Frame<xp_ffi::app::scene::list::layered::Device>>::detach"
    resources = ("<xp_ffi::app::epub::abi::XpEpubLeaves as "
                 "xp_ffi::app::epub::render_resources::PhysicalResources>::detach_source")
    target = "(anonymous namespace)::physicalDisplaySource(XpDisplaySource*)"

    def setUp(self):
        self.direct = {"glue": {self.drop}, self.drop: {"other", "shared"}}
        self.leaf = dict(index=63, field="display_source", function=self.target)
        self.blocks = {
            "shared": "100 <shared>:\n100: abcd lw a5,252(a0)\n104: abcd li a0,0\n106: abcd jr a5\n",
            self.drop: "200: 1111 beqz a0,206 <skip>\n202: 2222 j 100 <shared>",
            self.layers: "300: 3333 j 100 <shared>",
            self.resources: "400: 4444 j 100 <shared>",
        }
        self.lines = """crates/xp-ffi/src/app/scene/shown.rs:
shown.rs 170 0x200
shown.rs 0 0x202
shown.rs - 0x206
crates/xp-ffi/src/app/scene/list/layered.rs:
layered.rs 376 0x2fc
layered.rs - 0x304
crates/xp-ffi/src/app/epub/render_physical.rs:
render_physical.rs 25 0x400
render_physical.rs - 0x404"""


class DisplayDetach(SharedDetachFixture, unittest.TestCase):
    def check_tail(self):
        return replay.detach_tail("glue", self.direct, self.blocks, [self.leaf], self.lines)

    def test_all_three_callers_have_their_own_evidence(self):
        self.assertEqual(self.check_tail(), [
            dict(caller="shared", pcs=["106"], target=self.target, source=f"{name} at {pc} {source}")
            for name, pc, source in ((self.drop, "202", "scene/shown.rs:171"),
                                     (self.layers, "300", "scene/list/layered.rs:376"),
                                     (self.resources, "400", "epub/render_physical.rs:25"))])

    def test_unknown_caller(self):
        for edge in ("j 100 <shared>", "jal t0,100 <shared>", "beqz a0,104 <shared+0x4>"):
            self.blocks["unexpected"] = "500: 1111 " + edge
            with self.subTest(edge=edge), self.assertRaisesRegex(linked.ConfigError, "unexpected"):
                self.check_tail()

    def test_missing_caller(self):
        del self.blocks[self.layers]
        with self.assertRaisesRegex(linked.ConfigError, "layers::Frame"):
            self.check_tail()

    def test_shared_tail_and_indirect_call_in_glue(self):
        self.blocks["glue"] = "500: 1111 jalr a1"
        with self.assertRaisesRegex(linked.ConfigError, "Unexpected display_source dispatch in glue"):
            self.check_tail()

    def test_call_or_duplicate_jump(self):
        for body in ("300: 1111 jal 100 <shared>", "300: 1111 j 100 <shared>\n304: 2222 j 100 <shared>"):
            self.blocks[self.layers] = body
            with self.assertRaisesRegex(linked.ConfigError, "layers::Frame"):
                self.check_tail()

    def test_changed_target(self):
        self.leaf["function"] = "another_target"
        with self.assertRaisesRegex(linked.ConfigError, "shown::Frame"):
            self.check_tail()

    def test_changed_slot_or_tail(self):
        body = self.blocks["shared"]
        for old, new in (("252", "256"), ("a0,0", "a0,1"), ("jr a5", "jr a4")):
            self.blocks["shared"] = body.replace(old, new)
            with self.subTest(old=old), self.assertRaisesRegex(linked.ConfigError, "shown::Frame"):
                self.check_tail()

    def test_wrong_line_for_each_caller(self):
        original = self.lines
        for old, name in (("170", "shown::Frame"), ("376", "layers::Frame"), ("25", "detach_source")):
            self.lines = original.replace(old, "999")
            with self.subTest(old=old), self.assertRaisesRegex(linked.ConfigError, name):
                self.check_tail()


def default_detach_bindings(glue, direct, blocks, leaf, lines, traces):
    """Exercise qualify's profile selection and real bind without constructing the rest of an ELF."""
    path = Path(replay.__file__)
    qualify, = [n for n in ast.parse(path.read_text()).body if isinstance(n, ast.FunctionDef) and n.name == "qualify"]
    helpers = [n for n in qualify.body if isinstance(n, ast.FunctionDef) and n.name in ("bind", "callback")]
    # Supply the decoded line table and stop after the loop that installs the handlers.
    start, = [i for i, n in enumerate(qualify.body) if isinstance(n, ast.Assign)
              and ast.unparse(n.targets[0]) == "decoded"]
    end, = [i for i, n in enumerate(qualify.body) if isinstance(n, ast.For) and ast.unparse(n.iter) == "entries"]
    module = ast.Module(helpers + qualify.body[start + 1:end + 1], type_ignores=[])
    handlers, proof = defaultdict(set), []
    target = leaf["function"]
    scope = dict(vars(replay), release=False, freed=glue, direct=direct, blocks=blocks, leaves=[leaf], decoded=lines,
                 lend=target, frames={target: 0}, traces=defaultdict(list, traces), proof=proof, handlers=handlers)
    exec(compile(module, str(path), "exec"), scope)
    return handlers, proof


class DefaultSharedDisplayDetach(SharedDetachFixture, unittest.TestCase):
    glue = "core::ptr::drop_glue::<xp_ffi::app::scene::shown::Frame>"

    def setUp(self):
        super().setUp()
        self.blocks[self.glue] = f"180: 1111 jal 1f8 <{self.drop}>"
        self.blocks[self.drop] = """1f8: 1111 andi a0,a0,1
1fa: 1111 beqz a0,206 <skip>
1fc: 1111 jal t0,600 <app>
200: 1111 beqz a0,206 <skip>
202: 2222 j 100 <shared>
206: 1111 ret"""
        self.blocks["app"] = """600: 1111 lui a0,0x10000
604: 2222 addi a0,a0,16
608: 3333 lw a0,400(a0)
60c: 4444 jr t0"""
        self.direct = {self.glue: {self.drop}, self.drop: {"app", "shared"},
                       self.layers: {"shared"}, self.resources: {"shared"}}

    def check_tail(self):
        handlers, proof = default_detach_bindings(self.glue, self.direct, self.blocks, self.leaf, self.lines,
                                                  {"shared": [("106", [], [])]})
        self.assertEqual(handlers, {"shared": {self.target}})
        return proof

    def test_default_shared_tail(self):
        entries = self.check_tail()
        self.assertEqual([entry["caller"] for entry in entries], ["shared"] * 3)
        self.assertEqual([entry["pcs"] for entry in entries], [["106"]] * 3)
        self.assertEqual([entry["target"] for entry in entries], [self.target] * 3)
        self.assertEqual([entry["source"] for entry in entries], [
            f"{self.drop} at 202 scene/shown.rs:171", f"{self.layers} at 300 scene/list/layered.rs:376",
            f"{self.resources} at 400 epub/render_physical.rs:25"])

    def test_call_before_guard(self):
        self.blocks[self.drop] = self.blocks[self.drop].replace("jal t0,600 <app>", "jalr a1")
        with self.assertRaisesRegex(linked.ConfigError, "Unexpected display_source dispatch in .*shown::Frame"):
            self.check_tail()

    def test_guard_before_helper_is_insufficient(self):
        self.blocks[self.drop] = self.blocks[self.drop].replace("200: 1111 beqz", "200: 1111 bnez")
        with self.assertRaisesRegex(linked.ConfigError, "Missing guard in .*shown::Frame"):
            self.check_tail()

    def test_helper_cannot_enter_tail(self):
        self.blocks["app"] = self.blocks["app"].replace("jr t0", "j 104")
        with self.assertRaisesRegex(linked.ConfigError, "Unexpected display_source entry from app at 60c"):
            self.check_tail()


class DirectDisplayDetach(unittest.TestCase):
    layers = DisplayDetach.layers
    resources = DisplayDetach.resources

    def setUp(self):
        self.leaf = dict(index=63, field="display_source", function=DisplayDetach.target)
        self.blocks = {
            self.layers: "300: 3333 lw a5,252(a0)\n304: 4444 li a0,0\n306: 5555 jr a5\n308: 6666 ret\n",
            self.resources: "400: 3333 lw a5,252(a0)\n404: 4444 li a0,0\n406: 5555 jr a5\n",
        }
        self.lines = """crates/xp-ffi/src/app/scene/list/layered.rs:
layered.rs 376 0x300
layered.rs - 0x304
crates/xp-ffi/src/app/epub/render_physical.rs:
render_physical.rs 48 0x304
render_physical.rs - 0x308
render_physical.rs 26 0x400
render_physical.rs - 0x408"""

    def check(self):
        return replay.direct_detaches(self.blocks, [self.leaf], self.lines)

    def release(self):
        return replay.detach_tail("glue", {"glue": {"app", "strip"}}, self.blocks, [self.leaf], self.lines)

    def inline_drop(self):
        self.blocks["glue"] = """200: 1111 jal t0,600 <app>
204: 2222 beqz a0,20e <skip>
206: 3333 lw a1,252(a0)
20a: 4444 li a0,0
20c: 5555 jalr a1
20e: 6666 j 700 <strip>"""
        self.lines += """
crates/xp-ffi/src/app/scene/shown.rs:
shown.rs 170 0x204
shown.rs 171 0x206
crates/xp-ffi/src/app/epub/render_physical.rs:
render_physical.rs 48 0x20a
render_physical.rs - 0x20e"""

    def test_inline_release(self):
        self.inline_drop()
        self.assertEqual(self.release(), [
            dict(caller="glue", pcs=None, target=DisplayDetach.target, source="epub/render_physical.rs:"),
            *self.check()])

    def test_default_inline_drop(self):
        self.inline_drop()
        self.blocks["glue"] = "1fc: 1111 beqz a0,20e <skip>\n" + self.blocks["glue"]
        traces = {"glue": [("20c", [], ["epub/render_physical.rs:48"])],
                  self.layers: [("306", [], [])], self.resources: [("406", [], [])]}
        handlers, entries = default_detach_bindings("glue", {"glue": {"app", "strip"}}, self.blocks,
                                                    self.leaf, self.lines, traces)
        self.assertEqual(handlers, {name: {DisplayDetach.target} for name in traces})
        self.assertEqual(entries, [
            dict(caller="glue", pcs=["20c"], target=DisplayDetach.target, source="epub/render_physical.rs:"),
            *self.check()])

    def test_release_mixed_with_shared_tail(self):
        self.inline_drop()
        self.blocks["shared"] = "100 <shared>:\n100: abcd lw a5,252(a0)\n104: abcd li a0,0\n106: abcd jr a5"
        self.blocks["other"] = "500: 1111 j 100 <shared>"
        with self.assertRaisesRegex(linked.ConfigError, "entry from other"):
            self.release()

    def test_release_glue_dispatch(self):
        self.inline_drop()
        for old, new in (("beqz", "bnez"), ("20e <skip>", "20c"), ("252", "256"), ("li a0,0", "li a0,1"),
                         ("jalr a1", "jalr a3"), ("200:", "1fe: abcd jalr a4\n200:")):
            with self.subTest(new=new), patch.dict(self.blocks):
                self.blocks["glue"] = self.blocks["glue"].replace(old, new)
                with self.assertRaisesRegex(linked.ConfigError, "Review display_source dispatch in glue"):
                    self.release()

    def test_release_missing_dispatch(self):
        self.inline_drop()
        self.blocks[self.resources] = "400: 3333 ret"
        with self.assertRaisesRegex(linked.ConfigError, "dispatch in .*detach_source"):
            self.release()

    def test_release_jump_past_load(self):
        self.inline_drop()
        for pc in ("206", "20a", "20c", "304", "306", "404", "406"):
            self.blocks["other"] = f"500: 1111 beqz a0,{pc}"
            with self.subTest(pc=pc), self.assertRaisesRegex(linked.ConfigError, "entry from other"):
                self.release()

    def test_release_glue_locations(self):
        self.inline_drop()
        original = self.lines
        for line in ("170 0x204", "171 0x206", "48 0x20a"):
            self.lines = original.replace(line, "999 " + line.split()[1])
            with self.subTest(line=line), self.assertRaisesRegex(linked.ConfigError, "location in glue"):
                self.release()

    def test_both_dispatches(self):
        self.assertEqual(self.check(), [
            dict(caller=self.layers, pcs=["306"], target=DisplayDetach.target, source="scene/list/layered.rs:376"),
            dict(caller=self.resources, pcs=["406"], target=DisplayDetach.target, source="epub/render_physical.rs:26"),
        ])

    def test_missing_entry(self):
        for name in self.blocks:
            with self.subTest(name=name), patch.dict(self.blocks):
                del self.blocks[name]
                with self.assertRaisesRegex(linked.ConfigError, "dispatch"):
                    self.check()

    def test_second_dispatch(self):
        for name in self.blocks:
            for op in ("jalr a3", "jr a5", "jalr t0,8(s0)"):
                with self.subTest(name=name, op=op), patch.dict(self.blocks):
                    self.blocks[name] += "500: 1111 " + op
                    with self.assertRaises(linked.ConfigError):
                        self.check()

    def test_target_or_table_slot(self):
        for change in (dict(function="other"), dict(index=62)):
            with self.subTest(change=change), patch.dict(self.leaf, change), self.assertRaises(linked.ConfigError):
                self.check()

    def test_changed_dispatch(self):
        for name in self.blocks:
            for old, new in (("252", "248"), ("a0,0", "a0,1"), ("jr a5", "jalr a5"), ("jr a5", "jr a4")):
                with self.subTest(name=name, new=new), patch.dict(self.blocks):
                    self.blocks[name] = self.blocks[name].replace(old, new)
                    with self.assertRaises(linked.ConfigError):
                        self.check()

    def test_changed_source(self):
        original = self.lines
        for line in ("376", "48", "26"):
            self.lines = original.replace(line, "999")
            with self.subTest(line=line), self.assertRaises(linked.ConfigError):
                self.check()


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
        for slot, name in replay.KEPT.items():
            for line, frames in ((f"rustslot {slot} paint", {"paint": 0}), (f"rustslot {slot} {name}", {})):
                with self.assertRaisesRegex(linked.ConfigError, "Changed kept screen slot"):
                    replay.bindings([line], frames)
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
                platform_names.ALLOCATOR, "heap_caps_malloc"]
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


class SlotCall(unittest.TestCase):
    LOAD = "421acd54:\t0d852583          \tlw\ta1,216(a0)\n"
    ARGUMENT = "421acd58:\t2c442503          \tlw\ta0,708(s0)\n"
    CALL = "421acd5c:\t9582                \tjalr\ta1\n"

    def test_an_argument_may_load_between_the_slot_and_the_call(self):
        self.assertTrue(slot_call(self.LOAD + self.CALL, 216))
        self.assertTrue(slot_call(self.LOAD + self.ARGUMENT + self.CALL, 216))

    def test_another_target_or_a_longer_gap_is_rejected(self):
        replaced = self.ARGUMENT.replace("a0,", "a1,")
        moved = "421acd58:\t85aa                \tmv\ta1,a0\n"
        for code in (self.LOAD + replaced + self.CALL, self.LOAD + moved + self.CALL,
                     self.LOAD + 2 * self.ARGUMENT + self.CALL, self.LOAD + self.ARGUMENT,
                     self.LOAD + self.ARGUMENT + self.CALL.replace("a1", "a5")):
            self.assertFalse(slot_call(code, 216), code)
        self.assertFalse(slot_call(self.LOAD + self.ARGUMENT + self.CALL, 212))


if __name__ == "__main__":
    unittest.main()
