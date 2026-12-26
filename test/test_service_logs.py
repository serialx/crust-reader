"""The parser rejects callback calls while allowing methods and pointer loans."""
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from check_service_logs import violations


class ServiceLogs(unittest.TestCase):
    def test_raw_callback_calls(self):
        for expr in ("(self.leaves.log)(0, tag, text)", "((leaves . log_enabled))\n(0)",
                     "(leaves. /* filter */ r#log) (0, tag, text)"):
            with self.subTest(expr=expr):
                self.assertTrue(list(violations("app/epub/text.rs", expr)))
                self.assertTrue(list(violations("settings/browser.rs", expr)))

    def test_leaf_methods_loans_and_unrelated_tables(self):
        for file, expression in (
            ("app/epub/logging.rs", "(self.log_enabled)(level)"),
            ("app/epub/logging.rs", "(self.log)(level, tag, text)"),
            ("settings/browser.rs", "(IO.log)(event, path, code)"),
            ("app/epub/text.rs", 'self.log(text); pass(leaves.log); "(raw.log)(0)" // (raw.log)(0)'),
        ):
            self.assertFalse(list(violations(file, expression)))
