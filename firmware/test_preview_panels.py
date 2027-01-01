import unittest

from check_panels import events, verify


class PanelTrace(unittest.TestCase):
    def test_rejects_data_wait_order_and_missing_sleep(self):
        sample = ["step begin", "begin", (0, b"\x12"), "end", ("wait", 8, 3), "step sleep"]
        self.assertEqual(len(verify(sample, sample)), 64)
        for index, replacement in [(2, (1, b"\x12")), (2, (0, b"\x11")), (4, ("wait", 7, 3))]:
            with self.assertRaises(ValueError):
                verify(sample, sample[:index] + [replacement] + sample[index+1:])
        with self.assertRaises(ValueError):
            verify(sample, sample[:-1])
        with self.assertRaises(ValueError):
            verify(sample[:-1], sample[:-1])

    def test_uc_refresh_counts_one_wait_and_rejects_truncated_data(self):
        trace = ("wait.begin refresh polarity=3\nwait.begin poll polarity=3\n"
                 "wait.end poll\nwait.end refresh\nwait.begin poll polarity=3\n")
        self.assertEqual(list(events(trace, 18)), [("wait", 8, 3), ("wait", 7, 3)])
        with self.assertRaises(ValueError):
            list(events("pin.write 18 0\nspi.bytes n=2 hex=01\n", 18))
