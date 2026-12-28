"""Run the ledger command against local commits. No upstream clone is needed."""
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


SCRIPT = Path(__file__).resolve().parents[1] / "scripts/upstream_ledger.py"


class LedgerTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        temp = tempfile.TemporaryDirectory()
        cls.addClassCleanup(temp.cleanup)
        cls.repo = Path(temp.name)

        def git(*args):
            return subprocess.check_output(["git", "-C", cls.repo, *args], text=True).strip()

        git("init", "-q")
        for name in ("base", "one", "two"):
            git("-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid",
                "-c", "core.hooksPath=/dev/null", "commit", "--allow-empty", "--no-gpg-sign",
                "-qm", name)
        cls.two, cls.one, cls.base = git("rev-list", "HEAD").splitlines()

    def invoke(self, *rows, failure=None):
        ledger = self.repo / "ledger.md"
        ledger.write_text("| Commit | Subject | State |\n| --- | --- | --- |\n" +
                          "".join(f"| {commit} | Example | {state} |\n" for commit, state in rows),
                          encoding="utf-8")
        result = subprocess.run([sys.executable, SCRIPT, self.repo, "HEAD~2..HEAD", "--ledger", ledger],
                                capture_output=True, text=True)
        if failure:
            self.assertEqual(result.returncode, 1)
            self.assertIn(failure, result.stderr)
        else:
            self.assertEqual(result.returncode, 0, result.stderr)
        return result.stdout

    def test_grouped_rows(self):
        output = self.invoke((self.one[:8], "needs decision"), (self.two, "planned"))
        self.assertIn(f"planned (1)\n| {self.two} | Example | planned |", output)
        self.assertIn(f"needs decision (1)\n| {self.one[:8]} | Example | needs decision |", output)
        self.assertLess(output.index(self.two), output.index(self.one[:8]))

    def test_missing(self):
        self.invoke((self.one, "taken"), failure=f"missing row for {self.two}")

    def test_duplicate_even_with_different_hash_lengths(self):
        self.invoke((self.one, "taken"), (self.two, "planned"), (self.one[:8], "not needed"),
                    failure="duplicate row")

    def test_unknown_state(self):
        self.invoke((self.one, "later"), (self.two, "planned"), failure="unknown state")

    def test_outside_range(self):
        self.invoke((self.one, "taken"), (self.two, "planned"), (self.base[:8], "not needed"),
                    failure="outside range")


if __name__ == "__main__":
    unittest.main()
