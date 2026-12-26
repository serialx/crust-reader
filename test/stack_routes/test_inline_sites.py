"""Evidence required before using a linked instruction's inline scopes."""
from contextlib import redirect_stdout
from io import StringIO
from itertools import permutations
import json
from pathlib import Path
import random
import tempfile
import unittest
from unittest.mock import patch

from fake_addr2line import drop
from inline_sites import Reader, longest, source_lines
from linked import ConfigError


FULL = (("leaf", "a.rs:3"), ("middle", "b.rs:5"), ("root", "c.rs:7"))
SHORT = (("middle", "a.rs:3"), ("root", "c.rs:7"))
OUTER = (("root", "a.rs:3"),)


def record(pc, chain):
    return f"0x{pc}\n" + "".join(f"{name}\n{line}\n" for name, line in chain)


class InlineSites(unittest.TestCase):
    def test_single_full_answer_wins_in_any_order(self):
        for answers in permutations([SHORT, OUTER, FULL, SHORT, OUTER]):
            self.assertEqual(longest("42", answers), FULL)

    def test_conflict_in_one_answer_stops_the_audit(self):
        for reason, answer in (
            ("outer functions", (("other", "a.rs:3"),)),
            ("instruction lines", (("root", "a.rs:4"),)),
            ("inline chains", (("other", "a.rs:3"), *FULL[1:])),
            ("inline chains", (("leaf", "a.rs:3"), FULL[-1])),
            ("inline chains", (SHORT[0], ("root", "c.rs:8"))),
        ):
            with self.subTest(answer=answer), self.assertRaisesRegex(ConfigError, reason + " at 0x42"):
                longest("42", [FULL] * 4 + [answer])

    @patch("inline_sites.subprocess.check_output")
    def test_per_elf_cache_and_summary(self, run):
        reader = Reader("image", "target-")
        self.assertEqual(reader.lookup([]), {})
        run.assert_not_called()
        run.side_effect = [record("42", chain) + record("43", OUTER)
                           for chain in (OUTER, FULL, SHORT, OUTER, FULL)]
        self.assertEqual(reader.lookup(["42", "43", "42"]), {"42": FULL, "43": OUTER})
        self.assertEqual(reader.lookup(["43", "42"])["42"], FULL)
        self.assertEqual(run.call_count, 5)
        for call in run.call_args_list:
            self.assertEqual(call.args[0], ["target-addr2line", "-aifC", "-e", "image"])
            self.assertEqual(call.kwargs["input"], "0x42\n0x43\n")
        with tempfile.TemporaryDirectory() as folder, redirect_stdout(StringIO()) as message:
            reader.summarize(Path(folder))
            report = json.loads((Path(folder) / "inline-summary.json").read_text())
            self.assertEqual(report, dict(addresses=2, differed=1, pcs=["42"]))
            self.assertIn("1 of 2 addresses differed", message.getvalue())
        run.side_effect = [record("42", OUTER)] * 5
        self.assertEqual(Reader("second", "target-").lookup(["42"])["42"], OUTER)

    @patch("inline_sites.subprocess.check_output")
    def test_dropped_duplicate_reordered_and_incomplete_records(self, run):
        a, b = record("42", FULL), record("43", FULL)
        for reply in ("", a, a + a, b + a, a + b + b, a + "0x43\n", a + b + "orphan\n"):
            with self.subTest(reply=reply), self.assertRaises(ConfigError):
                run.return_value = reply
                Reader("image", "").lookup(["42", "43"])
        run.return_value = "file.rs:2\n"
        with self.assertRaisesRegex(ConfigError, "expected 2 source lines"):
            source_lines("addr2line", "image", ["42", "43"])

    def test_seeded_faults_preserve_instruction_and_outer_name(self):
        text = "".join(record(f"{n:x}", FULL) for n in range(1000))
        rows, changed = drop(text, random.Random(1))
        self.assertEqual((rows, changed), drop(text, random.Random(1)))
        self.assertNotEqual(changed, drop(text, random.Random(2))[1])
        self.assertEqual(len(set(changed)), 20)
        for row in rows:
            chain = tuple(zip(row[1::2], row[2::2]))
            self.assertEqual(chain != FULL, row[0] in changed)
            self.assertEqual(longest(row[0][2:], [FULL, chain]), FULL)
