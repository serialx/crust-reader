"""The build and report commands must fail before producing misleading output."""
import contextlib
import io
import os
from pathlib import Path
import subprocess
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

    def test_version_is_tied_to_the_source_commit(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "firmware").mkdir()
            revision = root / "firmware/revision"
            revision.write_text("abcdef1234" * 4)
            label = build.development_version(root)
            self.assertEqual(label, "2.1.0-crust.11-dev-abcdef123")
            self.assertLess(len(label), 32)
            revision.write_text("not a commit")
            with self.assertRaises(ValueError):
                build.development_version(root)
            revision.write_text("$Format:%H$")
            with mock.patch.object(build.subprocess, "check_output", return_value="abcdef1234" * 4):
                self.assertEqual(build.development_version(root), label)

    def test_rust_paths_are_one_argument_even_with_spaces(self):
        wrapper = build.WORK / "remap.sh"
        checkout = f"--remap-path-prefix={build.ROOT}=/crust"
        # Capture the compiler arguments, including paths in panic diagnostics.
        def arguments():
            return subprocess.check_output([wrapper, "printf", "%s\\n", "source.rs"], text=True).splitlines()

        sysroot = "/tool kit/rust"
        default = Path.home() / ".rustup/toolchains/rust"
        with mock.patch.dict(os.environ), mock.patch.object(build, "CHIP", "esp32c3"):
            os.environ["CRUST_RUST_PATH_MAP"] = build.sysroot_map(sysroot)
            self.assertEqual(arguments(), ["source.rs", f"--remap-path-prefix={sysroot}={default}", checkout])
            os.environ["CRUST_RUST_PATH_MAP"] = build.sysroot_map(str(default))
            self.assertEqual(arguments(), ["source.rs", checkout])
        for chip in ("esp32s3", "esp32c61"):
            with mock.patch.dict(os.environ), mock.patch.object(build, "CHIP", chip):
                os.environ["CRUST_RUST_PATH_MAP"] = build.sysroot_map(sysroot)
                self.assertEqual(arguments(), ["source.rs", f"--remap-path-prefix={sysroot}=/crust-rust", checkout])

    def test_card_year_uses_build_date_only_in_releases(self):
        self.assertEqual(build.card_year(False, "1767225600"), 1970)
        self.assertEqual(build.card_year(True, "1767225600"), 2026)
        self.assertEqual(build.card_year(True, None), build.datetime.date.today().year)
        with self.assertRaises(ValueError):
            build.card_year(True, "not an epoch")

    def test_release_without_epoch_dates_the_card_before_fixing_descriptor_time(self):
        class StopBeforeCompilation(Exception):
            pass

        with mock.patch.dict(build.os.environ, {}, clear=True), \
                mock.patch.object(sys, "argv", ["build", "default", "--release"]), \
                mock.patch.object(build.os, "chdir"), \
                mock.patch.object(build, "offline_sources", side_effect=StopBeforeCompilation):
            with self.assertRaises(StopBeforeCompilation):
                build.main()
            self.assertEqual(build.os.environ["CRUST_CARD_YEAR"], str(build.datetime.date.today().year))
            self.assertEqual(build.os.environ["SOURCE_DATE_EPOCH"], "0")

    def test_bad_profile_does_not_start_cargo(self):
        with mock.patch.object(build.subprocess, "run") as execute:
            self.check_error(build, ["unknown"])
            execute.assert_not_called()

    def test_missing_image_or_broken_elf(self):
        with TemporaryDirectory() as tmp:
            self.check_error(report, [tmp])
            (Path(tmp) / "firmware.elf").write_bytes(b"truncated")
            self.check_error(report, [tmp])
