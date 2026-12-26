"""The recovery probe must identify an unambiguous allocation before starting GDB."""
import unittest

from lane_kit.park_probe import book_allocation


SITE = """422b52ca: li a0,276
422b52ce: auipc ra,0xfe0cc
422b52d2: jalr -612(ra) # 4038106a <heap_caps_malloc>
422b52d6: beqz a0,422b5320 <anywhere+0x16c>
"""


class ParkProbeTests(unittest.TestCase):
    def test_find_call_and_null_branch_without_owner_name(self):
        self.assertEqual(book_allocation(SITE), ('422b52ce', '422b52d6'))
        direct = SITE.replace('auipc ra,0xfe0cc\n422b52d2: jalr -612(ra) #', 'jal')
        self.assertEqual(book_allocation(direct), ('422b52ce', '422b52d6'))

    def test_refuse_missing_or_changed_allocation(self):
        for text in ('', SITE.replace('276', '272'), SITE.replace('heap_caps_malloc', 'other'),
                     SITE.replace('beqz a0', 'beqz a1'), SITE.replace('beqz', 'bnez')):
            with self.subTest(text=text), self.assertRaisesRegex(ValueError, '276-byte reader book.*found 0'):
                book_allocation(text)

    def test_never_guess_between_two_sites(self):
        with self.assertRaisesRegex(ValueError, 'found 2'):
            book_allocation(SITE + SITE.replace('422b', '422c'))
