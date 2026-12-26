"""Check aligned function references in the two replay readers."""

import unittest

import replay
import replay_dictionary


class AlignedReferences(unittest.TestCase):
    def references(self, high="401ab", reg="a1,a1", symbol="401ab000", kind="T", address="401ab000"):
        functions = {"visit": {"address": address}}
        symbols = [f"{symbol} 00000040 {kind} visit"]
        blocks = {"paint": f"40000010: 401ab5b7 lui a1,0x{high}\n40000014: 00058593 mv {reg}\n"}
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


if __name__ == "__main__":
    unittest.main()
