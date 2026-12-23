"""Host test of scripts/patch_arduino_hwcdc.py with a stand-in for PlatformIO's build environment."""
import json
from pathlib import Path
import tempfile
import unittest

SCRIPT = Path(__file__).resolve().parents[1] / "scripts/patch_arduino_hwcdc.py"

# The two places of arduino-esp32 3.3.11 cores/esp32/HWCDC.cpp that the patch reads.
SOURCE = """static inline void hw_cdc_enable_tx_intr(void) {
  portENTER_CRITICAL_SAFE(&hw_cdc_tx_mux);
  usb_serial_jtag_ll_ena_intr_mask(USB_SERIAL_JTAG_INTR_SERIAL_IN_EMPTY);
  portEXIT_CRITICAL_SAFE(&hw_cdc_tx_mux);
}
static void hw_cdc_isr_handler(void *arg) {
    if (tx_ring_buf != NULL && usb_serial_jtag_ll_txfifo_writable() == 1) {
      usb_serial_jtag_ll_clr_intsts_mask(USB_SERIAL_JTAG_INTR_SERIAL_IN_EMPTY);
    } else {
      usb_serial_jtag_ll_clr_intsts_mask(USB_SERIAL_JTAG_INTR_SERIAL_IN_EMPTY);
    }
}
"""
FLUSH = "usb_serial_jtag_ll_txfifo_flush();"


class Node:
    def __init__(self, path):
        self.path = path

    def srcnode(self):
        return self

    def get_abspath(self):
        return str(self.path)


class Env:
    def __init__(self, root):
        self.root = root

    def PioPlatform(self):
        return self

    def get_package_dir(self, name):
        return str(self.root / name)

    def subst(self, text):
        return text.replace("$BUILD_DIR", str(self.root / "build"))

    def File(self, path):
        return Node(Path(path))

    def AddBuildMiddleware(self, callback, pattern):
        self.middleware = (callback, pattern)


class PatchHwcdc(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.env = Env(Path(temporary.name).resolve())
        framework = self.env.root / "framework-arduinoespressif32"
        self.upstream = framework / "cores/esp32/HWCDC.cpp"
        self.package = framework / "package.json"
        self.upstream.parent.mkdir(parents=True)
        self.upstream.write_text(SOURCE)
        self.package.write_text(json.dumps({"version": "3.3.11"}))
        scope = {"Import": lambda name: None, "env": self.env}
        exec(compile(SCRIPT.read_text(), str(SCRIPT), "exec"), scope)
        self.patch, self.pattern = self.env.middleware

    def run_patch(self):
        return self.patch(self.env, Node(self.upstream)).path

    def test_applies_once_and_leaves_the_package_alone(self):
        target = self.run_patch()
        text = target.read_text()
        self.assertEqual(target, self.env.root / "build/patched/HWCDC.cpp")
        self.assertEqual(self.pattern, "*HWCDC.cpp")
        self.assertEqual(text.count(FLUSH), 2)
        enable, interrupt = text.split("static void hw_cdc_isr_handler")
        # The recovery stays inside the lock; the interrupt checks the FIFO after its last clear.
        self.assertLess(enable.index(FLUSH), enable.index("portEXIT_CRITICAL_SAFE"))
        self.assertLess(interrupt.rindex("clr_intsts_mask"), interrupt.index(FLUSH))
        # Without the added lines the text is the upstream text.
        added = [line for line in text.splitlines() if line not in SOURCE.splitlines()]
        self.assertEqual(len(added), 8)
        self.assertEqual(self.upstream.read_text(), SOURCE)

    def test_second_run_is_a_no_op(self):
        target = self.run_patch()
        before = (target.read_bytes(), target.stat().st_mtime_ns)
        self.assertEqual(self.run_patch(), target)
        self.assertEqual((target.read_bytes(), target.stat().st_mtime_ns), before)

    def test_wrong_input_fails_and_writes_nothing(self):
        wrong = {
            "patched already": self.run_patch().read_text(),
            "no enable": SOURCE.replace("ena_intr_mask", "other"),
            "no clear": SOURCE.replace("    } else {\n", "    } {\n"),
            "two clears": SOURCE + SOURCE[SOURCE.index("    } else {"):],
        }
        (self.env.root / "build/patched/HWCDC.cpp").unlink()
        for name, text in wrong.items():
            with self.subTest(name):
                self.upstream.write_text(text)
                with self.assertRaisesRegex(RuntimeError, "Review the Arduino HWCDC"):
                    self.run_patch()
        self.upstream.write_text(SOURCE)
        self.package.write_text(json.dumps({"version": "3.3.12"}))
        with self.assertRaisesRegex(RuntimeError, "Review the Arduino HWCDC"):
            self.run_patch()
        self.assertFalse((self.env.root / "build/patched/HWCDC.cpp").exists())

    def test_other_file_with_the_same_name_is_untouched(self):
        other = Node(self.env.root / "lib/HWCDC.cpp")
        self.assertIs(self.patch(self.env, other), other)


if __name__ == "__main__":
    unittest.main()
