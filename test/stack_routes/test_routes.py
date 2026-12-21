"""Small synthetic linked images exercise the production edge and budget checks."""

import tempfile
import unittest
from pathlib import Path

import linked
from graph_inventory import png_read_thunk
from current import CHILD_RESULT, DELIVER, POP_RESULT, bind_reader_record, result_path
from overlay_rebind import DIALOG_CREATE, DIALOG_OWNER, dialog_lifetimes, inline_binding
from budgets import check, KEYBOARD, OVERRUN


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
