"""The theme writer still needs all four address points at page boundaries."""
import unittest

from settings_theme import theme_vtables


class ThemeAddress(unittest.TestCase):
    body = """420883e0: 3c3717b7 lui a5,0x3c371
420883e4: 00078793 mv a5,a5
420883e8: c11c sw a5,0(a0)
"""
    tables = {"RoundedRaffTheme": (0x3c370ff8, 28), "BaseTheme": (0x3c370fa4, 28)}

    def test_labelled_and_page_aligned(self):
        body = "42088394: fac78793 addi a5,a5,-84 # 3c370fac <vtable for BaseTheme+0x8>\n"
        self.assertEqual(theme_vtables(body + self.body, self.tables), set(self.tables))

    def test_wrong_page_register_offset_or_sequence_is_not_evidence(self):
        with self.assertRaises(AssertionError):
            theme_vtables(self.body.replace("0x3c371", "0x3c372"), self.tables)
        for before, after in [("mv a5,a5", "mv a5,a4"),
                              ("0(a0)", "4(a0)"),
                              ("420883e8", "420883e8: 0001 nop\n420883ea")]:
            with self.subTest(change=after):
                self.assertEqual(theme_vtables(self.body.replace(before, after), self.tables), set())
