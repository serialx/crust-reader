#!/usr/bin/env python3
"""Check live reader bindings and synthetic linked graphs without a target build."""

import contextlib
import io
import json
import pathlib
import sys
import tempfile
import unittest
from unittest import mock

ROOT = pathlib.Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "scripts"))
import reader_chain_guard as guard


class LiveReaderTests(unittest.TestCase):
    def setUp(self):
        self.config = json.loads((guard.CONFIG / "roots.json").read_text())

    def test_shipped_reader(self):
        # Exported source trees have no gitlink to compare with the SDK checkout.
        if (ROOT / ".git").exists():
            layouts, policy = guard.check_source_evidence(self.config)
        else:
            layouts, policy = guard.source_layouts(ROOT, self.config)
        self.assertIn("popup_show", layouts["EPUB"][1])
        self.assertIn("thumbnail_path", layouts["App"][1])
        self.assertIn("screenshot_source", layouts["Runtime"][1])
        self.assertNotIn("yield_task", layouts["Runtime"][1])
        self.assertIn("Runtime.render_lock", policy["patch"])

    def test_lost_runtime_slot(self):
        spec = self.config["root_tables"]["Runtime"]
        text = (ROOT / spec["source"]).read_text()
        with tempfile.TemporaryDirectory() as directory:
            path = pathlib.Path(directory) / "runtime.cpp"
            path.write_text(text.replace(".raw_input_sample =", ".old_raw_input_sample ="))
            spec["source"] = str(path)
            with self.assertRaisesRegex(ValueError, "Runtime: .*missing .*raw_input_sample"):
                guard.source_layouts(ROOT, self.config)

    def test_missing_named_root(self):
        del self.config["root_tables"]["Runtime"]
        with self.assertRaisesRegex(ValueError, "Runtime"):
            guard.source_layouts(ROOT, self.config)

    def test_stale_sdk_pin(self):
        self.config["sdk_pin"] = "0" * 40
        tree = "160000 commit " + "1" * 40 + "\tfreeink-sdk\n"
        with mock.patch.object(guard.subprocess, "check_output", return_value=tree):
            with self.assertRaisesRegex(ValueError, "SDK callback evidence pin"):
                guard.check_source_evidence(self.config)

    def test_missing_path(self):
        self.config["root_tables"]["App"]["source"] = "removed/RustAppResources.cpp"
        with self.assertRaisesRegex(FileNotFoundError, "RustAppResources.cpp"):
            guard.source_layouts(ROOT, self.config)

    def altered_reader(self, before, after):
        # Substitute only the real reader initializer and keep the rest of the tree.
        source = self.config["root_tables"]["EPUB"]["source"]
        text = (ROOT / source).read_text()
        self.assertEqual(text.count(before), 1)
        with tempfile.TemporaryDirectory() as directory:
            path = pathlib.Path(directory) / "RustEpubResources.cpp"
            path.write_text(text.replace(before, after))
            self.config["root_tables"]["EPUB"]["source"] = str(path)
            evidence = self.config["source_evidence"].pop(source)
            self.config["source_evidence"][str(path)] = evidence
            guard.source_layouts(ROOT, self.config)

    def test_lost_reader_slot(self):
        with self.assertRaisesRegex(ValueError, "missing .*popup_show"):
            self.altered_reader(".popup_show =", ".old_popup_show =")

    def test_wrong_choice_sent_back_to_rust(self):
        with self.assertRaisesRegex(ValueError, "missing callback evidence.*choose"):
            self.altered_reader(
                "choose(choiceContext, index)", "choose(choiceContext, 0)"
            )


def node(name, language, targets=()):
    return {
        "name": name,
        "language": language,
        "object": language + ".o",
        "edges": [{"target": t, "pc": "0x10", "kind": "jal"} for t in targets],
        "indirect": [],
        "references": [],
    }


class ChainGuardTests(unittest.TestCase):
    def setUp(self):
        fixture = json.loads((ROOT / "test/reader_chain_guard/graph.json").read_text())
        self.nodes = {
            int(address): value for address, value in fixture["nodes"].items()
        }
        self.roots = fixture["roots"]

    def report(self):
        return guard.analyse(self.nodes, self.roots)

    def test_cycles_first_return_and_repeated_crossings(self):
        report = self.report()
        bounds = {b["native"]: b for b in report["boundaries"]}
        self.assertEqual(set(bounds), {"native_front", "second_front"})
        self.assertEqual(bounds["native_front"]["returns"], ["rust_return"])
        self.assertEqual(bounds["second_front"]["callers"], ["rust_return"])

    def test_added_and_removed_caller_and_return(self):
        before = self.report()["boundaries"]
        self.nodes[3]["edges"].append({"target": 5, "kind": "j", "pc": "0x20"})
        self.nodes[5]["edges"].append({"target": 2, "kind": "jal", "pc": "0x22"})
        front = self.report()["boundaries"][0]
        self.assertIn(self.nodes[5]["name"], front["returns"])
        self.assertIn(self.nodes[5]["name"], front["callers"])
        self.nodes[3]["edges"].pop()
        self.nodes[5]["edges"].pop()
        self.assertEqual(self.report()["boundaries"], before)

    def test_each_source_callback_and_origin_must_exist(self):
        config = {
            "callback_roots": [],
            "callback_bindings": [
                {"root": "EPUB.test", "targets": ["rust_return"], "reason": "sink"}
            ],
        }
        roots = {"table:EPUB.test": 6}
        guard.add_source_callbacks(self.nodes, roots, config)
        self.assertIn(4, [e["target"] for e in self.nodes[6]["edges"]])
        with self.assertRaisesRegex(ValueError, "missing callback origin"):
            guard.add_source_callbacks(self.nodes, {}, config)
        config["callback_bindings"][0]["targets"].append("removed_callback")
        with self.assertRaisesRegex(ValueError, "removed_callback"):
            guard.add_source_callbacks(self.nodes, roots, config)

    def test_empty_callback_family(self):
        config = {
            "callback_roots": [{"pattern": "removed", "language": "native"}],
            "callback_bindings": [],
        }
        with self.assertRaisesRegex(ValueError, "missing linked callback family"):
            guard.add_source_callbacks(self.nodes, {}, config)

    def test_same_name_does_not_drop_a_callback_body(self):
        nodes = {address: node("reader", "rust") for address in (1, 2)}
        config = {
            "callback_roots": [
                {"pattern": "reader", "language": "rust", "reason": "fixture"}
            ],
            "callback_bindings": [],
        }
        roots = {}
        guard.add_source_callbacks(nodes, roots, config)
        self.assertCountEqual(roots.values(), [1, 2])

    def test_startup_patch_and_reserved_word(self):
        elf = mock.Mock(symbols=[("table", 16, 8, 1), ("lock", 32, 4, 2)])
        elf.read.return_value = bytes(4)
        args = (
            elf,
            {16: {"size": 8}},
            {32: node("lock", "native")},
            {"root_tables": {"T": {}}},
            {"T": ("table", ["reserved", "lock"])},
            {"reserved": {"T.reserved": []}, "patch": {"T.lock": ["lock"]}},
        )
        roots, decoded = guard.reader_roots(*args)
        self.assertEqual(roots, {"table:T.lock": 32})
        self.assertEqual(decoded[0]["target"], "reserved")
        elf.read.side_effect = [bytes(4), (32).to_bytes(4, "little")]
        with self.assertRaisesRegex(ValueError, "T.lock: expected zero"):
            guard.reader_roots(*args)

    def test_table_decode_includes_anonymous_rust_data(self):
        class SyntheticElf:
            symbols = (("named", 0x1000, 8, 1),)
            sections = ((0, 1, 2, 0x1000, 0, 0x100, 0, 0, 0, 0),)

            def read(self, address, size):
                return {
                    0x1000: b"\x00\x00\x00\x00\x02\x00\x00\x00",
                    0x1010: b"\x04\x00\x00\x00",
                }[address]

        tables = guard.decode_tables(
            SyntheticElf(),
            self.nodes,
            {"named": "callbacks"},
            [(0x1010, 0x1014, "lib.a(x.rcgu.o)")],
        )
        self.assertEqual(tables[0x1000]["entries"], [{"offset": 4, "target": 2}])
        self.assertEqual(tables[0x1010]["entries"], [{"offset": 0, "target": 4}])

    def test_rom_targets_are_reported_separately(self):
        source = """42000000 <reader>:
42000000: 000080e7 jalr 0(ra) # 40000358 <memcpy>
42000004: 000780e7 jalr a5
42000008: 8082 ret
"""
        nodes = guard.parse_disassembly(source, lambda _: "lib.a(x.rcgu.o)")
        report = guard.analyse(nodes, {"reader": 0x42000000})
        self.assertEqual(len(report["unresolved_external"]), 1)
        self.assertEqual(len(report["unresolved_indirect"]), 1)

    def test_indirect_sites_remain_visible_with_candidate_edges(self):
        self.nodes[2]["indirect"] = [{"pc": "0x24", "instruction": "jalr a5"}]
        self.assertEqual(
            self.report()["unresolved_indirect"][0]["function"], "native_front"
        )

    def test_no_symbol_name_language_heuristic(self):
        self.assertEqual(guard.object_language("build/libxp_ffi.a(foo.rcgu.o)"), "rust")
        self.assertEqual(guard.object_language("build/RustAdapter.cpp.o"), "native")
        self.assertEqual(guard.object_language(""), "unknown")
        self.assertFalse(
            any(
                b["native"] == "xp_native_is_actually_rust"
                for b in self.report()["boundaries"]
            )
        )

    def test_riscv_tail_call_branch_and_indirect(self):
        source = """42000000 <rust_reader>:
42000000: 000000ef jal 42000020 <native_entry>
42000004: 00000013 addi a0,a0,0 # 3c000000 <table>
42000008: 000080e7 jalr -4(ra) # 42000020 <native_entry>
4200000c: 000780e7 jalr a5
42000010: 8082 ret
42000020 <native_entry>:
42000020: a001 j 42000040 <rust_return>
42000022: c001 beqz a0,42000024 <native_entry+0x4>
42000024: 8082 ret
42000040 <rust_return>:
42000040: 8082 ret
"""
        nodes = guard.parse_disassembly(
            source, lambda a: "native.cpp.o" if a == 0x42000020 else "lib.a(x.rcgu.o)"
        )
        self.assertEqual(len(nodes[0x42000000]["indirect"]), 1)
        self.assertEqual(len(nodes[0x42000020]["edges"]), 1)
        report = guard.analyse(nodes, {"reader": 0x42000000})
        self.assertEqual(report["boundaries"][0]["returns"], ["rust_return"])

    def test_table_and_stack_callback_candidates(self):
        self.nodes[2]["references"] = [{"address": 0x1000, "pc": "0x30"}]
        tables = {
            0x1000: {
                "size": 8,
                "name": "callback table",
                "entries": [{"offset": 4, "target": 6}],
            }
        }
        guard.add_references(self.nodes, tables)
        # Native caller supplies the table to a Rust engine; its callback re-enters Rust.
        self.nodes[2]["edges"].append({"target": 5, "pc": "0x34", "kind": "jal"})
        guard.add_callback_candidates(self.nodes)
        self.assertIn(6, [e["target"] for e in self.nodes[5]["edges"]])
        self.assertIn(
            "xp_native_is_actually_rust",
            next(
                b for b in self.report()["boundaries"] if b["native"] == "second_front"
            )["callers"],
        )

    def test_map_language_uses_linked_ranges_not_discarded_sections(self):
        ranges, objects = guard.map_inventory("""LOAD libxp_ffi.a
 .text.dead 0x00000000 0x10 libxp_ffi.a(dead.rcgu.o)
 .text.live
                0x42000000 0x20 libxp_ffi.a(live.rcgu.o)
 .text.native 0x42000020 0x10 RustBridge.cpp.o
""")
        self.assertEqual(objects, ["libxp_ffi.a"])
        self.assertEqual(len(ranges), 2)
        self.assertEqual(guard.object_language(ranges[0][2]), "rust")


class DiagnosticTests(unittest.TestCase):
    setUp = ChainGuardTests.setUp
    report = ChainGuardTests.report

    def test_cli_reports_unresolved_sites_without_a_gate(self):
        self.nodes[9] = node("relay", "native")
        self.nodes[9]["indirect"] = [{"pc": "0x90", "instruction": "jalr a5"}]
        self.nodes[1]["edges"].append({"target": 9, "pc": "0x44", "kind": "jal"})
        with tempfile.TemporaryDirectory() as directory:
            path = pathlib.Path(directory) / "report.json"
            with (
                mock.patch.object(guard, "build_graph", return_value=self.report()),
                mock.patch("sys.argv", ["audit", "--report", str(path)]),
                contextlib.redirect_stdout(io.StringIO()),
            ):
                self.assertEqual(guard.main(), 0)
            self.assertTrue(json.loads(path.read_text())["unresolved_indirect"])

    def test_site_identity_tracks_instruction_but_not_address(self):
        self.nodes[2]["indirect"] = [{"pc": "0x20", "instruction": "jalr a5"}]
        first = self.report()["unresolved_indirect"][0]["id"]
        self.nodes[2]["indirect"][0]["pc"] = "0x9000"
        self.assertEqual(first, self.report()["unresolved_indirect"][0]["id"])
        self.nodes[2]["indirect"][0]["instruction"] = "jr a4"
        self.assertNotEqual(first, self.report()["unresolved_indirect"][0]["id"])
        self.nodes[2]["indirect"] = []
        self.assertEqual(self.report()["unresolved_indirect"], [])

    def test_same_caller_new_site(self):
        before = self.report()["boundaries"][0]
        self.nodes[1]["edges"].append({"target": 2, "pc": "0x99", "kind": "jal"})
        after = self.report()["boundaries"][0]
        self.assertEqual(before["callers"], after["callers"])
        self.assertNotEqual(before["call_sites"], after["call_sites"])

    def test_longer_route_with_same_endpoint(self):
        before = self.report()["boundaries"][0]
        self.nodes[9] = node("new_decision", "native", [4])
        self.nodes[2]["edges"].append({"target": 9, "pc": "0x90", "kind": "jal"})
        after = self.report()["boundaries"][0]
        self.assertEqual(before["returns"], after["returns"])
        self.assertNotEqual(before["native_contract"], after["native_contract"])

    def test_existing_unknown_with_changed_supplier(self):
        self.nodes[2]["indirect"] = [{"pc": "0x20", "instruction": "jalr a5"}]
        before = self.report()["contracts"]
        self.nodes[1]["code"] = ["store different_callback into shared_context"]
        self.assertNotEqual(before, self.report()["contracts"])

    def test_new_boundary_via_new_named_table(self):
        source = """42000000 <reader>:
42000000: 00000013 addi a0,a0,0 # 3c000000 <brand_new_callbacks>
42000004: 000780e7 jalr a5
42000020 <brand_new_native>:
42000020: 000000ef jal 42000040 <rust_callback>
42000040 <rust_callback>:
42000040: 8082 ret
"""
        nodes = guard.parse_disassembly(
            source, lambda a: "new.cpp.o" if a == 0x42000020 else "lib.a(x.rcgu.o)"
        )

        class FixtureElf:
            symbols = (("new", 0x3C000000, 4, 1),)
            sections = ()

            def read(self, address, size):
                return bytes.fromhex("20000042")

        tables = guard.decode_tables(
            FixtureElf(), nodes, {"new": "brand_new_callbacks"}
        )
        guard.add_references(nodes, tables)
        report = guard.analyse(nodes, {"reader": 0x42000000})
        self.assertEqual(report["boundaries"][0]["native"], "brand_new_native")

    def test_undecodable_table_still_reports_unknown_call(self):
        source = """42000300 <dynamic_table_caller>:
42000300: 00052783 lw a6,0(a0) # 3fc90000 <new_bss_callbacks>
42000304: 9802 jalr a6
"""
        self.nodes.update(guard.parse_disassembly(source, lambda _: "new.cpp.o"))
        self.nodes[1]["edges"].append(
            {"target": 0x42000300, "pc": "0x30", "kind": "jal"}
        )

        class FixtureElf:
            symbols = (("bss", 0x3FC90000, 4, 1),)
            sections = ()

            def read(self, address, size):
                raise ValueError("SHT_NOBITS has no linked bytes")

        tables = guard.decode_tables(
            FixtureElf(), self.nodes, {"bss": "new_bss_callbacks"}
        )
        self.assertEqual(tables, {})
        guard.add_references(self.nodes, tables)
        self.assertTrue(self.report()["unresolved_indirect"])

    def test_pointer_load_slots_and_relocation_are_stable(self):
        def parsed(base):
            source = f"""{base:08x} <reader>:
{base:08x}: 00052783 lw a5,24(a0)
{base + 4:08x}: 0007a783 lw a5,8(a5)
{base + 8:08x}: 000780e7 jalr a5
{base + 12:08x}: 8082 ret
"""
            return guard.analyse(
                guard.parse_disassembly(source, lambda _: "reader.cpp.o"),
                {"reader": base},
            )

        first, moved = parsed(0x42000000), parsed(0x42001000)
        self.assertEqual(first["contracts"], moved["contracts"])
        self.assertEqual(
            first["unresolved_indirect"][0]["id"], moved["unresolved_indirect"][0]["id"]
        )
        self.assertIn("+24]+8]", first["unresolved_indirect"][0]["pointer_source"])

    def test_indirect_call_via_ra_is_not_a_return(self):
        source = """42000000 <reader>:
42000000: 000080e7 jalr ra
42000004: 8082 jr ra
"""
        nodes = guard.parse_disassembly(source, lambda _: "reader.cpp.o")
        self.assertEqual(len(nodes[0x42000000]["indirect"]), 1)

    def test_numeric_lui_change_is_not_normalized_away(self):
        def contract(value):
            source = f"""42000000 <native>:
42000000: 00000537 lui a0,{value}
42000004: 8082 ret
"""
            nodes = guard.parse_disassembly(source, lambda _: "native.cpp.o")
            return guard.analyse(nodes, {"reader": 0x42000000})["contracts"]

        self.assertNotEqual(contract("0x10"), contract("0x20"))

    def test_global_pointer_source_uses_symbol_not_relocation_offset(self):
        def sites(offset):
            source = f"""42000000 <native>:
42000000: 000007b7 lui a5,0x3c000
42000004: 0007a783 lw a5,{offset}(a5) # 3c000100 <callbacks+0x8>
42000008: 9782 jalr a5
"""
            symbols = guard.ReferenceSymbols(
                [("callbacks", 0x3C0000F8, 16, 1)], {"callbacks": "callbacks"}
            )
            nodes = guard.parse_disassembly(source, lambda _: "native.cpp.o", symbols)
            return list(guard.site_identities(nodes[0x42000000]))

        self.assertEqual(sites(100)[0]["id"], sites(200)[0]["id"])
        self.assertIn("lw[symbol:callbacks+0x8]", sites(100)[0]["pointer_source"])

    def relocation_report(self, data_address, nearby, slot=8):
        source = f"""42000000 <reader>:
42000000: 000007b7 lui a5,0x3c000
42000004: 00078793 addi a5,a5,32 # {data_address:08x} <{nearby}>
42000008: 0007a783 lw a5,{slot}(a5)
4200000c: 9782 jalr a5
"""
        symbols = guard.ReferenceSymbols(
            [("terminator.1", 0x3C000000, 8, 1), ("unrelated", 0x3C000080, 4, 1)],
            {"terminator.1": "terminator.1", "unrelated": "unrelated"},
        )
        nodes = guard.parse_disassembly(source, lambda _: "reader.cpp.o", symbols)
        return guard.analyse(nodes, {"reader": 0x42000000})

    def test_unrelated_symbol_and_anonymous_data_relocation_pass(self):
        before = self.relocation_report(0x3C000054, "terminator.1+0x54")
        after = self.relocation_report(0x3C000094, "unrelated+0x14")
        self.assertEqual(before["contracts"], after["contracts"])
        self.assertEqual(
            before["unresolved_indirect"][0]["id"],
            after["unresolved_indirect"][0]["id"],
        )
        self.assertEqual(len(after["unowned_references"]), 1)
        self.assertNotIn("terminator", before["unresolved_indirect"][0]["id"])

    def test_actual_anonymous_table_slot_change_fails(self):
        before = self.relocation_report(0x3C000054, "terminator.1+0x54")
        after = self.relocation_report(0x3C000094, "unrelated+0x14", slot=12)
        self.assertNotEqual(before["contracts"], after["contracts"])
        self.assertNotEqual(
            before["unresolved_indirect"][0]["id"],
            after["unresolved_indirect"][0]["id"],
        )

    def test_verified_symbol_field_offset_is_retained(self):
        symbols = guard.ReferenceSymbols([("ops", 0x3C000000, 16, 1)], {"ops": "ops"})
        self.assertEqual(symbols.resolve(0x3C000008), "ops+0x8")
        self.assertEqual(symbols.resolve(0x3C00000C), "ops+0xc")
        self.assertIsNone(symbols.resolve(0x3C000010))

    def test_split_relocation_reused_without_second_annotation(self):
        def report(address):
            source = f"""42000000 <reader>:
42000000: 000007b7 lui a5,{hex(address >> 12)}
42000004: 00078693 addi a3,a5,{address & 4095} # {address:08x} <ops>
42000008: 00000713 li a4,0
4200000c: 00078793 addi a5,a5,{address & 4095}
42000010: 0007a783 lw a5,8(a5)
42000014: 9782 jalr a5
"""
            symbols = guard.ReferenceSymbols([("ops", address, 16, 1)], {"ops": "ops"})
            return guard.analyse(
                guard.parse_disassembly(source, lambda _: "reader.cpp.o", symbols),
                {"reader": 0x42000000},
            )

        before, after = report(0x3C000100), report(0x3C001200)
        self.assertEqual(before["contracts"], after["contracts"])
        self.assertEqual(
            before["unresolved_indirect"][0]["id"],
            after["unresolved_indirect"][0]["id"],
        )

    def test_commas_in_demangled_label_do_not_leave_raw_addresses(self):
        def code(address):
            source = f"""{address:08x} <reader(int, int)>:
{address:08x}: c501 beqz a0,{address + 4:08x} <reader(int, int)+0x4>
{address + 4:08x}: 8082 ret
"""
            symbols = guard.ReferenceSymbols(
                [("r", address, 8, 2)], {"r": "reader(int, int)"}
            )
            return guard.parse_disassembly(source, lambda _: "reader.cpp.o", symbols)[
                address
            ]["code"]

        self.assertEqual(code(0x42000000), code(0x42001000))

    def test_library_directory_hash_and_rust_cgu_are_not_identity(self):
        self.assertEqual(
            guard.object_id("build/lib123/Gfx/Renderer.cpp.o"),
            guard.object_id("build/lib456/Gfx/Renderer.cpp.o"),
        )
        self.assertEqual(
            guard.object_id("lib.a(xp_ffi-cgu.1.rcgu.o)"),
            guard.object_id("lib.a(xp_ffi-cgu.3.rcgu.o)"),
        )

    def test_linker_call_relaxation_preserves_contract_and_physical_sites(self):
        def report(long_call):
            call = (
                "42000004: 00010097 auipc ra,0x10\n42000008: ffc080e7 jalr -4(ra) # 42010000 <native>"
                if long_call
                else "42000004: 000000ef jal 42010000 <native>"
            )
            end = 0x4200000C if long_call else 0x42000008
            source = f"""42000000 <reader>:
42000000: c501 beqz a0,{end:08x} <reader+0x{end - 0x42000000:x}>
{call}
{end:08x}: 8082 ret
42010000 <native>:
42010000: 000000ef jal 42020000 <callback>
42010004: 8082 ret
42020000 <callback>:
42020000: 8082 ret
"""
            nodes = guard.parse_disassembly(
                source,
                lambda a: "native.cpp.o" if a == 0x42010000 else "lib.a(x.rcgu.o)",
            )
            return guard.analyse(nodes, {"reader": 0x42000000})

        short, long = report(False), report(True)
        self.assertEqual(short["contracts"], long["contracts"])
        self.assertEqual(
            short["boundaries"][0]["call_sites"], long["boundaries"][0]["call_sites"]
        )

    def test_high_parts_merge_equal_values_but_not_conflicting_values(self):
        def state(other):
            code = [
                (0x42000000, "beqz", "a0,4200000c <reader+0xc>"),
                (0x42000004, "lui", "s1,0x3c000"),
                (0x42000008, "j", "42000010 <reader+0x10>"),
                (0x4200000C, "lui", "s1," + other),
                (0x42000010, "jal", "42000100 <callee>"),
                (0x42000014, "addi", "a0,s1,32"),
            ]
            return guard.high_part_states(code)[5]

        self.assertEqual(state("0x3c000")["s1"][0], 0x3C000000)
        self.assertNotIn("s1", state("0x3c001"))

    def test_rust_codegen_hashes_do_not_define_contract_identity(self):
        left = (
            "build/lib.a(xp_ffi-1234567890abcdef.xp_ffi.1234567890abcdef-cgu.1.rcgu.o)"
        )
        right = left.replace("1234567890abcdef", "abcdef1234567890")
        self.assertEqual(guard.object_id(left), guard.object_id(right))

    def test_ambiguous_lto_object(self):
        self.assertEqual(guard.object_language("mixed.ltrans0.ltrans.o"), "unknown")


if __name__ == "__main__":
    unittest.main()
