"""Compile the two archived ClipSelection constructors unchanged."""
from pathlib import Path
import sys

root = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(root / 'test/reader_lifecycle'))
from test_popup_resource import definition

sys.path.insert(0, str(root / 'test/reader_children'))
from oracle_sources import native_text as reader_text
source = reader_text('src/activities/reader/ClipSelectionActivity.cpp')
anchor = 'ClipSelectionActivity::ClipSelectionActivity('
assert source.count(anchor) == 2
split = source.index(anchor, source.index(anchor) + len(anchor))
first = definition(source[:split], anchor)
second = definition(source[split:], anchor)
Path(sys.argv[1]).write_text(reader_text('src/activities/reader/ClipSelectionActivity.h') + first + '\n' + second + '\n')
