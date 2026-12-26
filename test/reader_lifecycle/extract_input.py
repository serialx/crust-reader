"""Extract production input policy for lazy-probe ordering traces."""
import pathlib
import sys
from extract import definition
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from input_sources import reader_services

repo, output = map(pathlib.Path, sys.argv[1:])
source = (repo / "src/activities/reader/ReaderUtils.h").read_text()
source += (repo / "test/reader_lifecycle/legacy_utils.inc").read_text()
source += (repo / "test/reader_lifecycle/xtc_menu.inc").read_text()
names = ["inline bool gestureAllowsSwipe(", "inline bool gestureAllowsTap(",
         "inline PageTurnResult detectPageTurn(",
         "inline TouchPageTurn detectTouchPageTurn(", "inline bool isTouchMenuTap(",
         "inline bool isTouchMenuGesture(", "inline bool handleBackNavigation("]
if "inline XpUiReaderInputServices inputServices(" in source:
    names = ["inline XpUiReaderInputConfig inputConfig(", "inline XpUiReaderInputServices inputServices("] + names
names = [name for name in names if name in source]
output.write_text("namespace ReaderUtils {\n" + "\n".join(reader_services(source) if name == "inline XpUiReaderInputServices inputServices(" else definition(source, name) for name in names) + "\n}\n")
