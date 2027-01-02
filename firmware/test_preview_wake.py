"""Exercise the preview parts of the guest's real wake path with the ports below."""
from pathlib import Path
import subprocess
import tempfile
import unittest

from guest import ROOT, section, translate


class PreviewWake(unittest.TestCase):
    def test_wake_light_switch_and_initial_home(self):
        path = ROOT / "src/main.cpp"
        main = translate(path, path.read_text(), preview=True)
        header = (ROOT / "firmware/guest/include/Application.h").read_text()
        switch = (ROOT / "src/util/SlideSwitch.h").read_text()
        code = (ROOT / "firmware/tests/preview_wake.cpp").read_text()
        code = code.replace("// SWITCH", switch[switch.index("inline bool slideSwitchOwns("):])
        code = code.replace("// POLICY", section(main, "#if FREEINK_MCU_S3\nstatic void applySlideSwitchAtWake",
                                                '#include "Application.h"'))
        code = code.replace("// BIND", section(header, "#if FREEINK_MCU_S3\n    restorePreviewLight",
                                              "  }\n  setupDisplayAndFonts"))
        code = code.replace("// SPLASH", section(header, "  bool cleanHome = false;", "  if (recovery)"))
        code = code.replace("/* HOME */", section(header, "(!sharedBackPower &&", " ||\n             APP_STATE.readerActivityLoadCount"))
        with tempfile.TemporaryDirectory() as folder:
            exe = Path(folder) / "wake"
            for a4 in [0, 1]:
                with self.subTest(a4=a4):
                    subprocess.run(["clang++", "-std=c++20", "-DFREEINK_MCU_S3=1",
                                    f"-DFREEINK_DEVICE_EEGO_A4={a4}", "-x", "c++", "-", "-o", exe],
                                   input=code, text=True, check=True)
                    subprocess.run([exe], check=True)
