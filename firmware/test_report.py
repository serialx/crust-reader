import unittest

from report import marks


class ReportTests(unittest.TestCase):
    def test_home_and_deepest_stacks(self):
        log = ("heap free=1 largest=1\n[FBF] Home bands=14\nheap free=4522 largest=4001\n"
               "stack unused io=4000 application=1400 render=1100\nEntering activity: Files\n"
               "heap free=1500 largest=1024\nstack unused io=3400 application=1800 render=890")
        result = marks(log)
        self.assertEqual((result["home_free"], result["home_largest"]), (4522, 4001))
        self.assertEqual(result["stack_unused"], dict(io=3400, application=1400, render=890))

    def test_product_has_no_serial_stack_marks(self):
        log = "[FBF] Home bands=35\n[MEM] Free: 129 bytes, Min Free: 120 bytes, MaxAlloc: 96 bytes"
        self.assertEqual(marks(log), dict(home_free=129, home_largest=96, stack_unused=None))

    def test_incomplete_or_mixed_session(self):
        for sample in ["", "heap free=40 largest=41", "Entering activity: Files\nheap free=41 largest=39",
                       "heap free=41 largest=39\nrst:0x3"]:
            with self.assertRaises(ValueError):
                marks("[FBF] Home bands=35\n" + sample)
        with self.assertRaises(ValueError):
            marks("heap free=41 largest=39")
