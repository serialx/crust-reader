"""Check J5D theme publication, file icons, safe areas and painted bytes."""
from collections import Counter
import hashlib
import subprocess
import sys

from test_theme_selection import ROOT, definition, trace


def source(path):
    return (ROOT / "src" / path).read_text()


def fixture(work, read):
    header = work / "CrossPointSettings.h"
    header.write_text(header.read_text().replace("uint8_t uiTheme{};", """
        uint8_t uiTheme{};
        int lanes{};
        int progressBarHeightPx = 6;
        bool textLaneVisible(bool rtc) const { return rtc && (lanes & 1); }
        bool showsProgressBar() const { return lanes & 2; }
        auto statusBarSpec() const { return *this; }
    """))
    fs = (ROOT / "lib/FsHelpers/FsHelpers.cpp").read_text()
    methods = ["namespace FsHelpers {", fs[fs.index("bool checkFileExtension("):
                                           fs.index("bool hasReflowableBookExtension(")], "}"]
    # Preserve the 17 native rows of the family oracle. file_icons/check.py
    # compares the Rust row choices for those same names against this parent.
    legacy = (ROOT / "test/file_icons/legacy.inc").read_text()
    methods.append(definition(legacy, "UIIcon UITheme::getFileIcon(").replace("UITheme::getFileIcon", "parentFileIcon"))
    ui = read("components/UITheme.cpp")
    for method in ("Rect UITheme::getContentArea", "Rect UITheme::getScreenSafeArea", "Rect UITheme::getHeaderRect",
                   "int UITheme::getStatusBarHeight", "int UITheme::getProgressBarHeight",
                   "int UITheme::getReaderStatusBarHeight", "int UITheme::getStatusBarOffsetY"):
        methods.append(definition(ui, method + "("))
    methods.append(definition(read("activities/settings/RustSettingsDrawing.cpp"), "void xp_settings_shell_theme_reload("))
    (work / "family.inc").write_text("\n".join(methods))


def check(data, counts, digest):
    assert Counter(row.split()[0] for row in data.decode().splitlines()) == counts
    actual = hashlib.sha256(data).hexdigest()
    if actual != digest:
        raise ValueError(f"Theme family record mismatch: {actual}")


def main(binary):
    records = trace(source, family=fixture)
    expected = dict(icon=17, install=24, metrics=48, area=1536, reader=384)
    golden = "d59cad5fbb4268da8ab6a96213712bc27cbc2ee74427b8c8a355f5284bdfd7bb"
    check(records, expected, golden)

    def shifted(path):
        return source(path).replace("safe.x - content.x,", "safe.x - content.x + 1,")

    try:
        check(trace(shifted, family=fixture), expected, golden)
    except ValueError:
        pass
    else:
        raise AssertionError("Missed shifted header")

    pictures = subprocess.check_output([binary, "theme-family"])
    digest = "b044c36fc334123aced78ec9aeaa5de8b42728aa6897262d90cd9f5acc8c2839"
    check(pictures, {"panel": 64}, digest)
    try:
        check(subprocess.check_output([binary, "theme-fault"]), {"panel": 64}, digest)
    except ValueError:
        return
    raise AssertionError("Missed planted panel bit")


if __name__ == "__main__":
    main(sys.argv[1])
