"""Ordered RV32 disassembly, relocation, link-map and PERF7 controls."""
from collections import Counter
from pathlib import Path
from types import SimpleNamespace
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
from opportunity import (
    Edge, Layout, Section, branch_hits, corroborate, new_width, relocation_sites,
    sections, settings_blocks, transfers, transitions,
)


MAP = """Linker script and memory map
.flash.text     0x42000000 0x100010
 .text.callee   0x42000000 0x8 libxp_ffi.a(xp_ffi-0.o)
                0x42000000 callee
                0x42000000 alias
 .text.neighbor 0x42000010 0x4 libother.a(other.o)
 .text.OUTLINED_FUNCTION_1
                0x42080000 0x8 libxp_ffi.a(xp_ffi-0.o)
 .text.caller   0x42100002 0xe libxp_ffi.a(xp_ffi-0.o)
.flash.rodata 0x43000000 0x8
"""

BACKWARD = """42100002:\tfff00097\tauipc\tx1,0xfff00
42100006:\tffe080e7\tjalr\tx1,-2(x1) # 42000000 <alias>
"""

RELOCS = """RELOCATION RECORDS FOR [.text.caller]:
00000000 R_RISCV_CALL_PLT  callee
00000000 R_RISCV_RELAX     *ABS*
00000008 R_RISCV_CALL      neighbor
00000008 R_RISCV_RELAX     *ABS*
00000010 R_RISCV_HI20      address
00000010 R_RISCV_RELAX     *ABS*
00000014 R_RISCV_CALL      unrelaxed
"""


class Placement(unittest.TestCase):
    def test_backward_pair_and_alias(self):
        rows = BACKWARD + """4210000a:\tff9ff0ef\tjal\tx1,42100002 <callee+0x100002>
4210000e:\t8082\tc.jr\tx1
"""
        edges = list(transfers(rows, Counter()))
        self.assertEqual(edges, [Edge(0x42100002, 0x42000000, 8, "call"),
                                 Edge(0x4210000a, 0x42100002, 4, "call")])
        model = Layout(sections(MAP), edges, {edges[0].pc}, [Counter({0x42100006: 7})])
        sites, probes = model.inventory()
        self.assertEqual([(pc, s["saved"]) for pc, s in sites.items()], [("0x42100002", 4)])
        price = probes[sites["0x42100002"]["probe"]]
        self.assertEqual((price["net"], price["instructions"]), (4, [7]))
        self.assertEqual(model.replay({0x42000000}), {0x42100002: 4})

    def test_no_credit_for_alias_annotation_on_near_pair(self):
        dump = BACKWARD.replace("fff00097", "00000097").replace("0xfff00", "0")
        edge, = transfers(dump, Counter())
        self.assertEqual(edge.target, 0x42100000)
        self.assertEqual(new_width(edge, 64), 8)
        inputs = sections(MAP)
        inputs[edge.target] = Section(edge.target, 2, ".text.alias", True)
        self.assertEqual(Layout(inputs, [edge], set(), []).inventory(), ({}, {}))

    def test_reject_load_mismatched_register_and_gap(self):
        dump = """42000000:\t00100097\tauipc\tx1,0x100
42000004:\t0000a083\tlw\tx1,0(x1)
42000008:\t00100097\tauipc\tx1,0x100
4200000c:\t000100e7\tjalr\tx1,0(x2)
42000010:\t00100097\tauipc\tx1,0x100
42000018:\t000080e7\tjalr\tx1,0(x1)
4200001c:\t00100317\tauipc\tx6,0x100
42000020:\t00030067\tjalr\tx0,0(x6)
42000024:\t00100317\tauipc\tx6,0x100
42000028:\t000302e7\tjalr\tx5,0(x6)
4200002c:\ta011\tc.j\t42000030 <jump>
"""
        self.assertEqual(list(transfers(dump, Counter())), [
            Edge(0x4200001c, 0x4210001c, 8, "tail"),
            Edge(0x42000024, 0x42100024, 8, "call"),
            Edge(0x4200002c, 0x42000030, 2, "jump")])

    def test_signed_reach(self):
        e = Edge(0, 10, 2, "call")
        self.assertEqual([new_width(e, d) for d in
                          (-1048578, -1048576, -2050, -2048, 2046, 2048, 1048574, 1048576)],
                         [8, 4, 4, 2, 2, 4, 4, 8])

    def test_short_losses_and_hot_cost(self):
        inputs = sections(MAP)
        inputs[0x41f40000] = Section(0x41f40000, 4, ".text.external", False)
        edges = [*transfers(BACKWARD, Counter()), Edge(0x42000010, 0x42000000, 2, "call"),
                 Edge(0x42000000, 0x41f40000, 4, "call")]
        hits = Counter({0x42100006: 9, 0x42000010: 100, 0x42000000: 7})
        model = Layout(inputs, edges, set(), [hits])
        widths = model.probe(inputs[0x42000000], model.anchor)
        self.assertEqual(list(widths.items()), [(0x42000000, 8), (0x42000010, 4), (0x42100002, 4)])
        price = model.price(widths)
        self.assertEqual((price["net"], price["instructions"]), (-2, [2]))
        self.assertEqual(model.replay({0x42000000}, True), {0x42000000: 8, 0x42000010: 4})

    def test_crossing_edge_has_neither_endpoint_in_moved_section(self):
        inputs = sections(MAP)
        inputs[0x4210000e] = Section(0x4210000e, 4, ".text.after", False)
        edge = Edge(0x42000010, 0x4210000e, 4, "call")
        model = Layout(inputs, [edge], set(), [])
        self.assertEqual(model.probe(inputs[0x42000000], model.anchor), {edge.pc: 8})

    def test_relocation_order_and_contracted_offset(self):
        seq = list(relocation_sites(RELOCS))
        self.assertEqual(seq, [(".text.caller", 0, "callee"), (".text.caller", 8, "neighbor")])
        inputs = sections(MAP)
        edges = {pc: Edge(pc, t, w, "call") for pc, t, w in (
            (0x42100002, 0x42000000, 4), (0x42100006, 0x42000010, 8))}
        symbols = {"callee": {0x42000000}, "neighbor": {0x42000010}}
        sites = {".text.caller": [(off, target) for _, off, target in seq]}
        args = inputs, edges, {".text.caller": 18}, sites, symbols
        self.assertEqual(corroborate(*args), set(edges))
        sites[".text.caller"][1] = (8, "callee")
        self.assertFalse(corroborate(*args))

    def test_w4_split_release_and_instruction_lengths(self):
        lines = ["S 4 5", "R 4 6", "S 4 10", "42000000 2 2", "40000000 1 1", "S 4 16",
                 "42000002 1 6", "M 4 2 16"]
        row = {"release": 6, "raw": 16}
        low, high = settings_blocks(lines, row)
        self.assertEqual([branch_hits(b, 0x42000000, b"\x01\0\x03\0\0\0", {0x42000002})
                          for b in (low, high)], [{0x42000002: 6}, {0x42000002: 8}])
        with self.assertRaisesRegex(ValueError, "slice count mismatch"):
            settings_blocks(lines[:-2] + lines[-1:], row)
        with self.assertRaisesRegex(ValueError, "wrong W4 release"):
            settings_blocks(lines, dict(row, release=7))
        with self.assertRaisesRegex(ValueError, "missing W4 display"):
            settings_blocks(lines[:-1], row)

    def test_position_matches_equal_widths_before_pairing(self):
        old = {"a": SimpleNamespace(calls={("b", False): [2, 4, 4], ("b", True): [8]})}
        new = {"a": SimpleNamespace(calls={("b", False): [4, 8], ("b", True): [4]})}
        self.assertEqual(transitions(old, new), {(2, 8, "call"): 1, (8, 4, "jump"): 1})


if __name__ == "__main__":
    unittest.main()
