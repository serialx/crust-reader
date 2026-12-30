"""A matching error picture does not establish which inputs reached the reader."""
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "rust/crates/crust-sim"))
import reader_inputs as inputs


class ReaderInputs(unittest.TestCase):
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
