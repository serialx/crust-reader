"""Exercise the failure modes without running Cargo for every mutant."""
from contextlib import redirect_stdout
from io import StringIO
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from family_border import SESSION, WITH_BARE, check


class BorderTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.folder = Path(tmp.name)
        self.scope = self.folder / "scope.tsv"
        self.limits = self.folder / "limits.tsv"
        self.kernels = self.folder / "kernels.tsv"
        self.files = {"family.rs": {"unsafe": 1}, "kit.rs": {"unsafe": 2}}
        self.bare = {"family.rs": 1}
        self.source = {"family.rs": "#[cfg(test)] fn a() {} fn b() {}", "kit.rs": ""}
        self.cap = (1, 0, 0, 1, 0, 0, 1)
        fields = "\t".join(WITH_BARE)
        self.scope.write_text(f"path\tgroup\tgate_items\nfamily.rs\t{SESSION}\t(test):fn a\n")
        self.limits.write_text(f"group\t{fields}\n{SESSION}\t1\t0\t0\t1\t0\t0\t1\n")
        self.kernels.write_text(
            f"path\tclass\tduty\tcallers\tgate_items\t{fields}\n"
            "kit.rs\tcard\tclose\tFiles\t-\t2\t0\t0\t0\t0\t0\t0\n")

    def scan(self):
        with redirect_stdout(StringIO()):
            check(self.folder, self.files, self.bare, groups={SESSION: ("family",)},
                  callers={"Files"}, kernel_count=1, ceilings={SESSION: self.cap},
                  source=self.source.__getitem__)

    def test_shared_kernel_is_not_charged_to_the_session(self):
        self.scan()

    def test_missing_path(self):
        del self.files["family.rs"]
        with self.assertRaisesRegex(ValueError, "missing or undeclared path"):
            self.scan()

    def test_undeclared_path(self):
        self.files["family/extra.rs"] = {}
        with self.assertRaisesRegex(ValueError, "undeclared path"):
            self.scan()

    def test_raised_limit_even_with_matching_inventory(self):
        self.files["family.rs"]["unsafe"] += 1
        self.limits.write_text(self.limits.read_text().replace("\t1\t0", "\t2\t0", 1))
        with self.assertRaisesRegex(ValueError, "raised limit"):
            self.scan()

    def test_duplicate_row(self):
        for file in (self.scope, self.kernels, self.limits):
            with self.subTest(file=file.name):
                original = file.read_text()
                file.write_text(original + original.splitlines(keepends=True)[1])
                with self.assertRaisesRegex(ValueError, "duplicate"):
                    self.scan()
                file.write_text(original)

    def test_gate_moved_in_the_same_file(self):
        self.source["family.rs"] = "fn a() {} #[cfg(test)] fn b() {}"
        with self.assertRaisesRegex(ValueError, "moved or changed"):
            self.scan()

    def test_unknown_caller(self):
        self.kernels.write_text(self.kernels.read_text().replace("Files", "Files, Other"))
        with self.assertRaisesRegex(ValueError, "unknown kernel caller"):
            self.scan()

    def test_missing_kernel(self):
        self.kernels.write_text(self.kernels.read_text().splitlines(keepends=True)[0])
        with self.assertRaisesRegex(ValueError, "missing or unexpected kernel"):
            self.scan()

    def test_stale_kernel(self):
        self.files["kit.rs"]["unsafe"] -= 1
        with self.assertRaisesRegex(ValueError, "kit.rs: unsafe"):
            self.scan()

    def test_increased_bare_operations(self):
        self.bare["family.rs"] += 1
        with self.assertRaisesRegex(ValueError, "bare_ops"):
            self.scan()


if __name__ == "__main__":
    unittest.main()
