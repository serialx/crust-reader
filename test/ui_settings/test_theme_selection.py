"""Keep the Rust selector and any remaining native writer on the same 240 parent rows."""
from itertools import product
import os
from pathlib import Path
import re
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(ROOT / "test"))
from reader_lifecycle.extract import definition
from theme_oracle import parent

HEADERS = ("BaseTheme.h", "lyra/LyraTheme.h", "lyra/Lyra3CoversTheme.h",
           "roundedraff/RoundedRaffTheme.h")


def trace(source):
    theme = source("components/UITheme.cpp")
    with TemporaryDirectory() as temp:
        work = Path(temp)
        headers = {}
        for name in HEADERS:
            path = "components/themes/" + name
            header = source(path).replace("class BaseTheme {", "class BaseTheme : public ThemeAllocation {")
            if source is parent and name == "BaseTheme.h":
                # The frozen vtable still needs its retired progress slot.
                header = re.sub(r"(virtual void fillPopupProgress\(.*\) const);", r"\1 {}", header)
            headers[Path(name).stem] = header
            (work / path).parent.mkdir(parents=True, exist_ok=True)
            (work / path).write_text(header)
        (work / "UITheme.h").write_text(source("components/UITheme.h").replace(" private:", " public:"))
        (work / "EpdFontFamily.h").write_text("namespace EpdFontFamily { enum Style { REGULAR }; }")
        enum = definition((ROOT / "src/CrossPointSettings.h").read_text(), "enum UI_THEME ")
        (work / "CrossPointSettings.h").write_text(
            "struct CrossPointSettings { " + enum + "; uint8_t uiTheme{}; } SETTINGS;")
        (work / "writer.inc").write_text("\n".join(definition(theme, signature) for signature in (
            "UITheme::UITheme(", "void UITheme::reload(", "void UITheme::changeTheme(",
            "bool UITheme::supportsCoverGrid(", "bool UITheme::hasCoverGridHome(",
            "void UITheme::setTheme(", "const ThemeMetrics& UITheme::getMetrics(")))

        # Painter stubs retire with their declarations. Keep the selection queries intact.
        lines = []
        for line in (HERE / "ThemeSelection.cpp").read_text().splitlines():
            stub = re.match(r"(?:void|Rect) (\w+)::(\w+)\(", line)
            if stub and not re.search(r"(?:void|Rect) " + stub[2] + r"\(", headers[stub[1]]):
                continue
            lines.append(line)
        (work / "selection.cpp").write_text("\n".join(lines))
        oracle = work / "oracle"
        subprocess.run([os.environ.get("CXX", "c++"), "-std=c++20", "-I", work,
                        "-I", ROOT / "lib/Memory", work / "selection.cpp", "-o", oracle], check=True)
        return subprocess.check_output([oracle], timeout=10)


def main():
    expected = trace(parent)
    rows = [tuple(map(int, line.split()[:5])) for line in expected.splitlines()]
    order = [(before, choice, hot, denied, psram) for psram, before, choice, hot, denied in
             product(range(2), range(5), range(6), range(2), range(2))]
    assert rows == order, "missing or reordered parent selection cases"
    with TemporaryDirectory() as temp:
        check = Path(temp) / "check"
        subprocess.run(["rustc", "--edition=2021", HERE / "theme_selection.rs", "-o", check], check=True)
        subprocess.run([check], input=expected, check=True, timeout=10)

    writer = ROOT / "src/components/UITheme.cpp"
    if writer.exists() and "void UITheme::setTheme(" in writer.read_text() and all(
            (ROOT / "src/components/themes" / name).exists() for name in HEADERS):
        actual = trace(lambda path: (ROOT / "src" / path).read_text())
        assert actual == expected, "native theme selection or row order differs from parent"


if __name__ == "__main__":
    main()
