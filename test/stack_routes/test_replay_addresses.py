"""Check aligned function references in the replay readers."""

import unittest

import replay
import replay_dictionary


class AlignedReferences(unittest.TestCase):
    def references(self, high="401ab", reg="a1,a1", symbol="401ab000", kind="T", address="401ab000"):
        functions = {"visit": {"address": address}}
        symbols = [f"{symbol} 00000040 {kind} visit"]
        blocks = {"paint": f"40000010: {high}5b7 lui a1,0x{high}\n40000014: 00058593 mv {reg}\n"}
        refs = replay.function_references(functions, blocks, symbols)
        return replay_dictionary.references(functions, refs, "visit")

    def test_page_aligned(self):
        self.assertEqual(self.references(), {"paint"})
        self.assertEqual(self.references(high="41c90", address="41c90000", symbol="41c90000", kind="t"), {"paint"})

    def test_different_target(self):
        self.assertFalse(self.references(high="401ac"))

    def test_no_function_at_address(self):
        self.assertFalse(self.references(symbol="401ab004"))
        self.assertFalse(self.references(symbol="401ab004", address="401ab004"))
        self.assertFalse(self.references(kind="D"))

    def test_different_register(self):
        for operands in ("a0,a1", "a1,a0", "a0,a0"):
            with self.subTest(operands=operands):
                self.assertFalse(self.references(reg=operands))


class SplitReferences(unittest.TestCase):
    # The physicalRenderOperation visitor at 4207a000 in 390b2d5dd.
    body = """4207a3cc: 4207a5b7 lui a1,0x4207a
4207a3d0: 4701 li a4,0
4207a3d2: 4681 li a3,0
4207a3d4: 8622 mv a2,s0
4207a3d6: 00058593 mv a1,a1
4207a3da: 9802 jalr a6
"""

    def annotated(self, body, address="4207a000"):
        functions = {"visit": {"address": address}}
        symbols = ["4207a000 0000004c t visit"]
        blocks = {"paint": body}
        result = replay.function_references(functions, blocks, symbols)
        self.assertEqual(blocks["paint"], body)
        return result["paint"]

    def refused(self, body):
        self.assertEqual(self.annotated(body), body)

    def test_split_load(self):
        self.assertEqual(self.annotated(self.body), self.body.replace("mv a1,a1", "mv a1,a1 # 4207a000 <visit>"))

    def test_read_register(self):
        self.refused(self.body.replace("8622 mv a2,s0", "862e mv a2,a1"))

    def test_write_register(self):
        self.refused(self.body.replace("4681 li a3,0", "4581 li a1,0"))

    def test_other_register(self):
        self.refused(self.body.replace("00058593 mv a1,a1", "00060613 mv a2,a2"))

    def test_nonzero_immediate(self):
        self.refused(self.body.replace("00058593", "00158593"))

    def test_compressed_move(self):
        self.refused(self.body.replace("00058593", "85ae"))

    def test_branch(self):
        self.refused(self.body.replace("4701 li a4,0", "c509 beqz a0,4207a3da <paint+0xe>"))

    def test_jump(self):
        self.refused(self.body.replace("4701 li a4,0", "a029 j 4207a3da <paint+0xe>"))

    def test_call(self):
        self.refused(self.body.replace("4701 li a4,0", "9802 jalr a6"))

    def test_return(self):
        self.refused(self.body.replace("4701 li a4,0", "8082 ret"))

    def test_branch_target(self):
        self.refused(self.body + "4207a3dc: f97d bnez a0,4207a3d2 <paint+0x6>\n")

    def test_jump_to_move(self):
        self.refused("4207a3ca: a031 j 4207a3d6 <paint+0xc>\n" + self.body)

    def test_interposed_nop(self):
        body = self.body.replace("4701 li a4,0", "0001 nop")
        self.assertIn("mv a1,a1 # 4207a000 <visit>", self.annotated(body))

    def test_overlapping_pc(self):
        self.refused(self.body.replace("4207a3da:", "4207a3d8:"))

    def test_address_gap(self):
        self.refused(self.body.replace("4207a3d2: 4681 li a3,0\n", ""))

    def test_symbol_disagreement(self):
        self.assertEqual(self.annotated(self.body, "42079000"), self.body)

if __name__ == "__main__":
    unittest.main()
