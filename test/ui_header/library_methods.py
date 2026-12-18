"""Compose the production Library painter and its frozen parent for pixel comparison."""
from pathlib import Path
import sys

root, output = map(Path, sys.argv[1:])
source = (root / "src/activities/library/LibraryPhysical.cpp").read_text()
start = source.index("void LibraryHeader::paintHeader(")
end = source.index("\n// End header painter", start)
parent = (root / "test/ui_header/native_oracle/library-paint-header.txt").read_text()
output.write_text(
    source[start:end].replace("LibraryHeader::", "HeaderOwner::")
    + parent.replace("LibraryListActivity::paintHeader", "HeaderOwner::paintBaseline")
)
