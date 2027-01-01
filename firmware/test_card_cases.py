"""Failure controls for the public FAT32 walk gate."""
import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import card_cases as gate


class CardCaseTests(unittest.TestCase):
    def test_compare_both_timestamps_on_a_damaged_card(self):
        seed = {gate.STATE: ["old", "hidden"]}
        product = {gate.STATE: ["new"]}
        gate.check_dates(product, {gate.STATE: ["new", "hidden"]}, "duplicate", seed)
        for fields in (["old", "hidden"], ["new", "changed"], ["new"]):
            with self.assertRaisesRegex(ValueError, "dates|timestamps"):
                gate.check_dates(product, {gate.STATE: fields}, "duplicate", seed)
        with self.assertRaisesRegex(ValueError, "timestamps"):
            gate.check_dates(product, {}, "clean", seed)

    def check_inventory(self, rows, case, product=False):
        with patch.object(gate, "image_files", return_value=rows):
            return gate.inventory(None, case, product)

    def test_resolution_and_lost_sibling(self):
        first = (gate.STATE, gate.state(True), {1})
        second = (gate.STATE, gate.state(False), {2})
        self.assertEqual(self.check_inventory([first, second], "duplicate"),
                         self.check_inventory([first], "duplicate", product=True))
        self.assertEqual(self.check_inventory([first, second], "repeated"),
                         self.check_inventory([second], "clean"))
        for case in ("duplicate", "repeated"):
            with self.assertRaises(ValueError):
                self.check_inventory([first], case)
            with self.assertRaises(ValueError):
                self.check_inventory([second, first], case)
        with self.assertRaises(ValueError):
            self.check_inventory([first, second], "clean")
        with self.assertRaises(ValueError):
            self.check_inventory([(gate.PNG, b"one", {1}), (gate.PNG, b"changed", {2})], "external")

    def test_session_times_only(self):
        def session(**fields):
            row = json.dumps(dict(start=123, secs=45, to=10) | fields, separators=(",", ":"))
            return self.check_inventory([("/.crosspoint/reading_sessions.jsonl", row.encode(), {1})], "clean")
        self.assertEqual(session(), session(start=42, secs=3))
        self.assertNotEqual(session(), session(to=11))

    def test_inherited_lfn_never_excuses_new_damage(self):
        with tempfile.TemporaryDirectory() as tmp:
            def check(warning, product=False):
                result = subprocess.CompletedProcess([], 206, warning, "")
                with patch.object(gate.card_check, "check", return_value=result):
                    return gate.report(None, Path(tmp) / "fsck", product)
            lfn = "Warning: Invalid long filename entry for /a\n"
            count = "Warning: Free space in FSInfo block (20) not correct (18)"
            self.assertEqual(check(lfn), [lfn.strip()])
            self.assertEqual(check(count, product=True), [])
            for warning in ("", lfn + "Warning: Found orphan cluster(s)", count):
                with self.assertRaises(ValueError):
                    check(warning)

    def test_steps_pair_all_inputs_and_states(self):
        script, commands, expected = gate.steps()
        self.assertEqual(len(expected), 33)
        self.assertEqual(len(commands), 65)
        self.assertEqual([s[5:] for s in script if s.startswith("mark:")], list(commands))
        # Only a new EPUB opened from Files needs a page before STATE.
        openings = [f"mark:serial-{i}" for i in (15, 33, 55)]
        self.assertEqual([script[i + 2] for i, step in enumerate(script)
                          if step == "wait-log:Rendered page in"], openings)
        self.assertEqual(expected[65], "Home")
