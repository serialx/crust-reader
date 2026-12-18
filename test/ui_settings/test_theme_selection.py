"""Compare a host-only Rust theme selector with the live C++ theme writer."""
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(ROOT / "test/reader_lifecycle"))
from extract import definition


def main():
    components = ROOT / "src/components"
    theme = (components / "UITheme.cpp").read_text()
    with TemporaryDirectory() as temp:
        work = Path(temp)
        # Keep the actual metrics and inline virtual queries. Intercept allocations
        # only on theme objects and observe cache validity before the next sample.
        base = work / "components/themes/BaseTheme.h"
        base.parent.mkdir(parents=True)
        base.write_text((components / "themes/BaseTheme.h").read_text().replace(
            "class BaseTheme {", "class BaseTheme : public ThemeAllocation {"))
        (work / "UITheme.h").write_text((components / "UITheme.h").read_text().replace(
            " private:", " public:"))
        (work / "EpdFontFamily.h").write_text("namespace EpdFontFamily { enum Style { REGULAR }; }")
        enum = definition((ROOT / "src/CrossPointSettings.h").read_text(), "enum UI_THEME ")
        (work / "CrossPointSettings.h").write_text(
            "struct CrossPointSettings { " + enum + "; uint8_t uiTheme{}; } SETTINGS;")
        (work / "writer.inc").write_text("\n".join(definition(theme, signature) for signature in (
            "UITheme::UITheme(", "void UITheme::reload(", "void UITheme::changeTheme(",
            "bool UITheme::supportsCoverGrid(", "bool UITheme::hasCoverGridHome(",
            "void UITheme::setTheme(", "const ThemeMetrics& UITheme::getMetrics(")))
        oracle = work / "oracle"
        subprocess.run([os.environ.get("CXX", "c++"), "-std=c++20", "-I", work, "-I", ROOT / "src",
                        "-I", ROOT / "lib/Memory", HERE / "ThemeSelection.cpp", "-o", oracle], check=True)
        check = work / "check"
        subprocess.run(["rustc", "--edition=2021", HERE / "theme_selection.rs", "-o", check], check=True)
        trace = subprocess.check_output([oracle], timeout=10)
        subprocess.run([check], input=trace, check=True, timeout=10)


if __name__ == "__main__":
    main()
