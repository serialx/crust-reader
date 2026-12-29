"""The host suite does not require PlatformIO or the embedded toolchains."""
from pathlib import Path
import sys
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
import check_board_features as boards


class BoardFeatures(unittest.TestCase):
    def test_unknown_device_names_profile_even_with_another_valid_flag(self):
        header = "#if FREEINK_DEVICE_A || FREEINK_DEVICE_B\n#endif"
        flags = [["FREEINK_DEVICE_A", "1"], "BOARD_HAS_PSRAM"]
        boards.validate_devices("sample", flags, header)
        with self.assertRaisesRegex(ValueError, "sample.*FREEINK_DEVICE_TYPO"):
            boards.validate_devices("sample", flags + ["FREEINK_DEVICE_TYPO"], header)
        with self.assertRaisesRegex(ValueError, "empty.*missing"):
            boards.validate_devices("empty", [], header)


if __name__ == "__main__":
    unittest.main()
