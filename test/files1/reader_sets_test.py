"""The Reader seal must notice new data in a block that used to be a hole."""
from contextlib import redirect_stderr, redirect_stdout
import hashlib
import io
import json
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "rust/crates/crust-sim"))
import reader_sets as sets


class ReaderSeal(unittest.TestCase):
    def setUp(self):
        work = tempfile.TemporaryDirectory()
        self.addCleanup(work.cleanup)
        self.root = Path(work.name) / "read72a"
        self.card = self.root / "cards/row/input.img"
        self.card.parent.mkdir(parents=True)
        self.size = 8 * sets.BLOCK + 3
        with self.card.open("wb") as out:
            out.write(b"book")
            out.seek(self.size - 1)
            out.write(b"x")
        self.other = self.root / "results.tsv"
        self.other.write_bytes(b"ok")
        self.seal = self.root / "SHA256SUMS"
        self.seal.write_text("".join(f"{hashlib.sha256(p.read_bytes()).hexdigest()}  {p.relative_to(self.root)}\n"
                                     for p in (self.card, self.other)))
        self.index = sets.index_path(self.root)
        self.verify(index=True)

    def verify(self, **kwargs):
        output = io.StringIO()
        with redirect_stderr(output), redirect_stdout(output):
            sets.verify(self.root, **kwargs)
        return output.getvalue()

    def put(self, pos, data):
        with self.card.open("r+b") as file:
            file.seek(pos)
            file.write(data)

    def test_changed_data(self):
        self.put(0, b"B")
        with self.assertRaisesRegex(ValueError, "changed data block 0|whole SHA-256 differs"):
            self.verify()
        saved = self.index.read_bytes()
        with self.assertRaisesRegex(ValueError, "whole SHA-256 differs"):
            self.verify(index=True)
        self.assertEqual(self.index.read_bytes(), saved)

    def test_new_data_in_hole(self):
        self.put(3 * sets.BLOCK, b"x")
        with self.assertRaisesRegex(ValueError, "nonzero byte in zero block 3|whole SHA-256 differs"):
            self.verify()

    def test_moved_block(self):
        self.put(0, bytes(4))
        self.put(5 * sets.BLOCK, b"book")
        with self.assertRaisesRegex(ValueError, "(changed|missing) data block 0|whole SHA-256 differs"):
            self.verify()

    def test_length(self):
        for size in (self.size - 1, self.size + 1):
            with self.subTest(size=size), self.card.open("r+b") as file:
                file.truncate(size)
                diagnostic = io.StringIO()
                with redirect_stderr(diagnostic), self.assertRaisesRegex(ValueError, "whole SHA-256 differs"):
                    sets.verify(self.root)
                self.assertIn(f"length {size}, expected {self.size}", diagnostic.getvalue())

    def test_inventory(self):
        extra = self.root / "added"
        extra.touch()
        with self.assertRaisesRegex(ValueError, "added file: added"):
            self.verify()
        extra.unlink()
        self.other.unlink()
        with self.assertRaisesRegex(ValueError, "missing file: results.tsv"):
            self.verify()

    def test_stale(self):
        data = json.loads(self.index.read_bytes())
        data["seal"] = "a" * 64
        self.index.write_text(json.dumps(data))
        with patch.object(sets, "sparse", side_effect=AssertionError):
            self.assertIn("stale binding " + data["seal"], self.verify())
            self.put(0, b"B")
            with self.assertRaisesRegex(ValueError, "whole SHA-256 differs"):
                self.verify()

    def test_bound_list_disagrees(self):
        data = json.loads(self.index.read_bytes())
        data["cards"]["cards/row/input.img"]["blocks"][0][1] = "0" * 64
        self.index.write_text(json.dumps(data))
        # Block comparison must fail even on test volumes without sparse files.
        with patch.object(sets, "extents", return_value={0, 8}):
            with self.assertRaisesRegex(ValueError, "changed data block 0"):
                self.verify()

    def test_dense(self):
        data = self.card.read_bytes()
        self.card.write_bytes(data)
        # A filesystem can report the entire image as data.
        with patch.object(sets.os, "lseek", return_value=self.size):
            self.assertIn("no hole information", self.verify())
        self.verify()
        with patch.object(sets.os, "lseek", side_effect=OSError):
            self.assertIn("no hole information", self.verify())
            self.put(0, b"B")
            with self.assertRaisesRegex(ValueError, "whole SHA-256 differs"):
                self.verify()

    def test_no_list_and_full(self):
        with patch.object(sets, "sparse", side_effect=AssertionError):
            self.verify(full=True)
            self.index.unlink()
            self.assertIn("using whole reads", self.verify())

    def test_other_file(self):
        self.other.write_bytes(b"no")
        with self.assertRaisesRegex(ValueError, "results.tsv: whole SHA-256 differs"):
            self.verify()


class ReaderResults(unittest.TestCase):
    def setUp(self):
        work = tempfile.TemporaryDirectory()
        self.addCleanup(work.cleanup)
        self.root = Path(work.name) / "read72a"
        self.root.mkdir()
        self.results = self.root / "results.tsv"
        self.rows = sets.LEGACY["read72a"]
        self.results.write_text("".join(f"{name} complete\n{name}\t{run}\t1\n"
                                        for name in self.rows for run in (1, 2)))

    def test_wrong_legacy_name(self):
        self.results.write_text(self.results.read_text().replace(self.rows[2], "other"))
        with self.assertRaisesRegex(ValueError, "recorded roster differs at row 3"):
            sets.roster(self.root, 1)

    def test_one_pass_compares_first_run(self):
        def replay(command, **kwargs):
            self.assertEqual(command[command.index("--runs") + 1], "1")
            name = command[-1]
            return sets.subprocess.CompletedProcess(command, 0, f"{name} complete\n{name}\t1\t1\n")

        with patch.object(sets.subprocess, "run", side_effect=replay), redirect_stdout(io.StringIO()):
            sets.run(self.root, "tools", "build", 1)
            self.results.write_text(self.results.read_text().replace("\t1\t1", "\t1\t2", 1))
            with self.assertRaisesRegex(ValueError, self.rows[0]):
                sets.run(self.root, "tools", "build", 1)


if __name__ == "__main__":
    unittest.main()
