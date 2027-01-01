"""Run the baseline's actual Home input code with deterministic input leaves."""
import gzip
from pathlib import Path
import subprocess
import tempfile
import unittest

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
BASE = "bcdfb338644ded71a1898a3b7f902feb40c1e6fc"


def original(path):
    return subprocess.check_output(["git", "show", f"{BASE}:{path}"], cwd=ROOT, text=True)


def method(source, signature):
    start = source.index(signature)
    opening = source.index("{", start)
    depth = 1
    end = opening + 1
    while depth:
        depth += (source[end] == "{") - (source[end] == "}")
        end += 1
    return source[start:end] + "\n"


def record_home(mutation=False):
    with tempfile.TemporaryDirectory() as directory:
        out = Path(directory)
        (out / "MappedInputManager.h").write_text((HERE / "input_leaves.h").read_text())
        (out / "ButtonNavigator.h").write_text(original("src/util/ButtonNavigator.h"))
        home = original("src/activities/home/HomeActivity.cpp")
        header = original("src/activities/home/HomeActivity.h")
        mapped = original("src/MappedInputManager.cpp")
        source = (HERE / "home_input.cpp").read_text()
        for name, result, args in [("menuItemToIndex", "int", "HomeMenuItem item, bool hasOpdsUrl"),
                                   ("indexToMenuItem", "HomeMenuItem", "int idx, bool hasOpdsUrl")]:
            body = method(header, f"static {result} {name}(")
            source += body.replace(f"static {result} {name}", f"{result} HomeActivity::{name}", 1)
        source += method(home, "int HomeActivity::getMenuItemCount()")
        loop = method(home, "void HomeActivity::loop()")
        # Apply fcb990c2 to the frozen menu API. A press alone no longer repaints.
        for row in ("coverTouch", "menuTouch"):
            begin = loop.index(f"if ({row} == MappedInputManager::RowTouch::Down)")
            end = loop.index("} else {", begin) + len("} else {")
            loop = loop[:begin] + f"if ({row} != MappedInputManager::RowTouch::Down) {{" + loop[end:]
        source += loop
        for name in ["rowTouch", "colTouch"]:
            source += method(mapped, f"MappedInputManager::RowTouch MappedInputManager::{name}(")
        source += original("src/util/ButtonNavigator.cpp").replace('#include "ButtonNavigator.h"', '')
        source += (HERE / "home_input_cases.cpp").read_text()
        if mutation:
            source = source.replace("buttonHeldLongEnough = mappedInput->getHeldTime() > continuousStartMs",
                                    "buttonHeldLongEnough = mappedInput->getHeldTime() >= continuousStartMs")
        (out / "input.cpp").write_text(source)
        subprocess.run(["c++", "-std=c++20", "-I" + str(out), str(out / "input.cpp"),
                        "-o", str(out / "input")], check=True)
        return subprocess.check_output([str(out / "input")])


def record_library(mutation=False):
    with tempfile.TemporaryDirectory() as directory:
        out = Path(directory)
        (out / "MappedInputManager.h").write_text((HERE / "input_leaves.h").read_text())
        (out / "ButtonNavigator.h").write_text(original("src/util/ButtonNavigator.h"))
        native = original("src/activities/library/LibraryListActivity.cpp")
        source = (HERE / "library_input.cpp").read_text()
        source += method(native, "constexpr bool isRecentSort(")
        source += method(native, "constexpr library::SortOrder orderForTab(")
        for result, names in [("int", ["selectedEntry"]),
                              ("bool", ["groupable", "deleteEligible", "handleCustomInput", "handleButtons"]),
                              ("void", ["selectTab", "toggleSortDirection", "stepTab", "handleBackAction", "navigateButtons"])]:
            for name in names:
                source += method(native, f"{result} LibraryListActivity::{name}(")
        source += original("src/util/ButtonNavigator.cpp").replace('#include "ButtonNavigator.h"', '')
        source += (HERE / "library_input_cases.cpp").read_text()
        if mutation:
            source = source.replace("if (!degraded) toggleSortDirection();", "toggleSortDirection();")
        (out / "input.cpp").write_text(source)
        sdk = ROOT / "freeink-sdk/libs/ui/FreeInkUI"
        subprocess.run(["c++", "-std=c++20", "-DFREEINK_CAP_TOUCH=0", "-DFREEINK_UI_COMPONENT_STYLE=0",
                        "-I" + str(out), "-I" + str(sdk / "include"), str(out / "input.cpp"),
                        str(sdk / "src/FreeInkUI.cpp"), "-o", str(out / "input")], check=True)
        return subprocess.check_output([str(out / "input")])


class HomeInput(unittest.TestCase):
    def test_native_library_transitions(self):
        self.assertEqual(record_library(), gzip.decompress((HERE / "library-input.golden.gz").read_bytes()))

    def test_degraded_sort_mutation(self):
        self.assertNotEqual(record_library(True), gzip.decompress((HERE / "library-input.golden.gz").read_bytes()))

    def test_native_home_transitions(self):
        self.assertEqual(record_home(), gzip.decompress((HERE / "home-input.golden.gz").read_bytes()))

    def test_repeat_boundary_mutation(self):
        self.assertNotEqual(record_home(True), gzip.decompress((HERE / "home-input.golden.gz").read_bytes()))


if __name__ == "__main__":
    unittest.main()
