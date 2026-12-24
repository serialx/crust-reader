"""The verdict of control_state.py on recorded consoles. No emulator."""
import unittest

import control_state


STEPS = control_state.CASES['end-book-next-back'][1]


def console(busy=0, press='event=INPUT_DONE held_ms=84', page=1):
    state = 'event=STATE available=1 busy={} activity=EpubReader spine={} page={} pages=1'
    rows = [state.format(0, 1, 1), state.format(0, 2, 1), state.format(busy, 1, page), press, state.format(0, 2, 1)]
    return [{'line': f'[1] [INF] [CTL] id={i} boot=7 {row}'} for i, row in enumerate(rows, 1)]


class VerdictTests(unittest.TestCase):
    def test_a_ready_reader_passes(self):
        self.assertEqual(control_state.verdict(STEPS, console()), [])

    def test_a_busy_reader_and_a_refused_press_fail(self):
        problems = control_state.verdict(STEPS, console(1, 'event=ERROR reason=BUSY'))
        self.assertEqual(problems, ['returned: available=1 busy=1', 'press PAGE_FORWARD: ERROR BUSY'])

    def test_a_wrong_page_fails(self):
        self.assertEqual(len(control_state.verdict(STEPS, console(page=2))), 1)

    def test_a_missing_answer_fails(self):
        self.assertTrue(control_state.verdict(STEPS, console()[:2]))

    def test_each_command_has_its_own_number(self):
        script, lines = control_state.expand(STEPS)
        self.assertEqual(lines['serial-4'], 'CMD:PRESS 4 PAGE_FORWARD')
        self.assertEqual(len([s for s in script if s.startswith('mark:serial-')]), 5)


if __name__ == '__main__':
    unittest.main()
