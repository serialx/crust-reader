"""Replay identical mapped frames on the old widget and the Rust-backed adapter."""
from pathlib import Path
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(ROOT / "test/reader_lifecycle"))
from test_popup_resource import popup_class, rust_link_flags

prefix = (ROOT / "test/reader_lifecycle/popup_resource_oracle.cpp").read_text().split("// ACTUAL_OPTION_POPUP")[0]
old = popup_class((HERE / "OptionPopup.h").read_text()).replace("OptionPopup", "LegacyOptions")
new = popup_class((ROOT / "src/components/OptionPopup.h").read_text())
with tempfile.TemporaryDirectory() as d:
    path = Path(d) / "compare.cpp"
    path.write_text(prefix + old + new + (HERE / "popup.inc").read_text())
    subprocess.run(["c++", "-std=c++20", "-O2", str(path), *rust_link_flags(), "-o", d + "/compare"], check=True)
    subprocess.run([d + "/compare"], check=True)
