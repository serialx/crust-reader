"""A matching error picture does not establish which inputs reached the reader."""
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "rust/crates/crust-sim"))
import files_run
import reader_inputs as inputs


class ReaderInputs(unittest.TestCase):
    def test_file_operations(self):
        with tempfile.TemporaryDirectory() as work:
            binary = Path(work) / "reader_inputs"
            subprocess.run(["clang++", "-std=c++20", Path(__file__).with_name("reader_inputs.cpp"), "-o", binary], check=True)
            subprocess.run([binary, "good"], check=True)
            for fault, reason in (("short", "short file read"), ("offset", "file seek offset"),
                                  ("rectangle", "safe rectangle")):
                with self.subTest(fault=fault):
                    result = subprocess.run([binary, fault], capture_output=True, text=True)
                    self.assertEqual(result.returncode, 1)
                    self.assertIn(reason, result.stderr)

    def test_opened_bytes_and_rename_destination(self):
        card = inputs.ledger.stored_card
        expected = card.inventory([("/Oracle.epub", b"abc", None)])
        for path, body in (("/Oracle.epub", b"abd"), ("/Orac1e.epub", b"abc")):
            with self.subTest(path=path), patch.object(card, "image_files", return_value=[(path, body, None)]):
                with self.assertRaisesRegex(ValueError, "differing card files.*Oracle.epub"):
                    inputs.ledger.verify_card("work.img", expected)

    def test_refused_firmware(self):
        console = ["[FLASH] validate: too small: 12"]
        inputs.firmware(console, ["validate: too small: 12"])
        for trace in ([], ["validate: accepted"]):
            with self.assertRaisesRegex(ValueError, "firmware refusal"):
                inputs.firmware(console, trace)

    def test_sleep_planes(self):
        from PIL import Image

        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            (root / "shots").mkdir()
            Image.new("L", (528, 792), 157).save(root / "shots/indic-list-sleep.png")
            parts = {"panel": {"requests": ["grayscale"], "refreshes": 1}}
            (root / "events.replay.1").write_bytes(b"\xff" * 52272)
            low = root / "events.replay.1.lsb"
            low.write_bytes(bytes(52272))
            files_run.sleep_shades(root / "events", root, parts)
            low.write_bytes(b"\x01" + bytes(52271))
            with self.assertRaisesRegex(ValueError, "sleep plane.lsb 1"):
                files_run.sleep_shades(root / "events", root, parts)

    def test_faces_and_mapping_lifetime(self):
        console = ["[SHAPE] Face ready at 1867/64 ppem: 79 glyphs, shared by 1, ..."]
        face = "shape face 1867 79 1"
        start, stop = "shape map 1", "shape unmap 1"
        inputs.shaping(console, [start, face, stop, start, stop])
        for trace, reason in [
            ([start, stop], "shaping event 1"),
            ([start, face, stop, face], "shaping event 2"),
            ([start, face, start, stop], "unexpected shaping event"),
            ([start, face, "shape unmap 2"], "unexpected shaping event"),
            ([face], "missing or unbalanced"),
            ([start, face], "missing or unbalanced"),
        ]:
            with self.subTest(trace=trace), self.assertRaisesRegex(ValueError, reason):
                inputs.shaping(console, trace)

    def test_prefix_before_progress_save(self):
        path = "/book/progress.bin"
        console = [inputs.MISSING + path]
        inputs.progress(console, ["progress missing " + path])
        for trace in [[], ["progress read " + path], ["progress missing /wrong/progress.bin"]]:
            with self.subTest(trace=trace), self.assertRaisesRegex(ValueError, "XTC progress prefix 1"):
                inputs.progress(console, trace)


if __name__ == "__main__":
    unittest.main()
