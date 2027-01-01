"""The build and report commands must fail before producing misleading output."""
import contextlib
import io
from pathlib import Path
import sys
from tempfile import TemporaryDirectory
import unittest
from unittest import mock

import build
import report


class CommandTests(unittest.TestCase):
    def check_error(self, module, args):
        with mock.patch.object(sys, "argv", [module.__name__, *args]), contextlib.redirect_stderr(io.StringIO()):
            with self.assertRaises(SystemExit) as failure:
                module.main()
            self.assertEqual(failure.exception.code, 2)

    def test_card_year_uses_build_date_only_in_releases(self):
        self.assertEqual(build.card_year(False, "1767225600"), 1970)
        self.assertEqual(build.card_year(True, "1767225600"), 2026)
        self.assertEqual(build.card_year(True, None), build.datetime.date.today().year)
        with self.assertRaises(ValueError):
            build.card_year(True, "not an epoch")

    def test_bad_profile_does_not_start_cargo(self):
        with mock.patch.object(build.subprocess, "run") as execute:
            self.check_error(build, ["unknown"])
            execute.assert_not_called()

    def test_missing_image_or_broken_elf(self):
        with TemporaryDirectory() as tmp:
            self.check_error(report, [tmp])
            (Path(tmp) / "firmware.elf").write_bytes(b"truncated")
            self.check_error(report, [tmp])
