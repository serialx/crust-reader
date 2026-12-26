import tempfile
import unittest
from pathlib import Path

import flash_driver as flash
from linked import ConfigError

ERASE = "esp_partition_erase_range"


class FlashDriver(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.source = Path(temporary.name) / "esp_flash_api.c"

    def driver(self, calls, statements=(), rom=()):
        """`calls` maps a function to its frame and children, `statements` to its indirect call."""
        functions = {n: dict(frame=size, calls=[]) for n, (size, _) in calls.items()}
        for n, target in rom:
            functions[n]["calls"].append(dict(name=target, target="0x40000000"))
        direct = {n: set(children) for n, (_, children) in calls.items()}
        self.source.write_text("".join(text + "\n" for _, text in statements))
        traces = {n: [(16, (n,), (f"{self.source}:{i}",))] for i, (n, _) in enumerate(statements, 1)}
        return flash.Driver(functions, direct, traces)

    def test_charges_the_deepest_chip_and_the_macros(self):
        calls = {ERASE: (16, ["esp_flash_erase_region"]), "esp_flash_erase_region": (80, []),
                 "spi_flash_chip_generic_erase_sector": (48, []), "spi_flash_chip_mxic_opi_erase_sector": (96, []),
                 "main_flash_region_protected": (32, ["deep"]), "deep": (200, [])}
        call = "err = chip->chip_drv->erase_sector(chip, erase_addr);"
        self.assertEqual(self.driver(calls, [("esp_flash_erase_region", call)]).tail(ERASE)[0], 16 + 80 + 96)
        call = "CHECK_WRITE_ADDRESS(chip, start, len);"
        self.assertEqual(self.driver(calls, [("esp_flash_erase_region", call)]).tail(ERASE)[0], 16 + 80 + 232)

    def test_an_unknown_call_stops_the_audit(self):
        calls = {ERASE: (16, [])}
        for call, message in (("err = callback(chip);", "Unbound flash driver call"),
                              ("chip->os_func->suspend(chip);", "Unknown flash driver field"),
                              ("chip->chip_drv->erase_sector(chip);", "No linked flash driver target")):
            with self.subTest(call=call), self.assertRaisesRegex(ConfigError, message):
                self.driver(calls, [(ERASE, call)]).tail(ERASE)
        with self.assertRaisesRegex(ConfigError, "Unknown ROM call"):
            self.driver(calls, rom=[(ERASE, "rom_function")]).tail(ERASE)
        with self.assertRaisesRegex(ConfigError, "Recursive flash driver route"):
            self.driver({ERASE: (16, ["a"]), "a": (1, ["b"]), "b": (1, ["a"])}).tail(ERASE)

    def test_a_missing_source_stops_the_audit(self):
        driver = self.driver({ERASE: (16, [])}, [(ERASE, "chip->os_func->start(chip);")])
        self.source.unlink()
        with self.assertRaisesRegex(ConfigError, "Missing ESP-IDF source"):
            driver.tail(ERASE)

    def test_the_log_needs_the_free_block_check(self):
        with tempfile.TemporaryDirectory() as root:
            for path, _ in flash.PREMISES:
                (Path(root) / path).parent.mkdir(parents=True, exist_ok=True)
                (Path(root) / path).write_text((flash.ROOT / path).read_text())
            flash.Driver({}, {}, {}, Path(root))
            source = Path(root) / "rust/crates/xp-ffi/src/font_shape/device.rs"
            source.write_text(source.read_text().replace("Self::largest_block() < 256", "Self::largest_block() < 0"))
            with self.assertRaisesRegex(ConfigError, "Review the flash driver premise"):
                flash.Driver({}, {}, {}, Path(root))


if __name__ == "__main__":
    unittest.main()
