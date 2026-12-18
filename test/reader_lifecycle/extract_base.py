"""Extract the frozen native reader lifecycle against deterministic leaves."""
import pathlib
import sys
import re
from extract import definition

repo, output = map(pathlib.Path, sys.argv[1:])
sys.path.insert(0, str(repo / 'test/reader_children'))
from oracle_sources import native_text
source = native_text('src/activities/reader/ReaderActivity.cpp')
names = (
    "uint8_t ReaderActivity::runBase(",
    "void ReaderActivity::rememberBookOnceRendered(",
    "void ReaderActivity::clearEndOfBookOptionsIfNeeded(",
    "bool ReaderActivity::endOfBookMenuActive(",
    "bool ReaderActivity::handleEndOfBookMenu(",
    "bool ReaderActivity::handleEndOfBookPageTurn(",
    "void ReaderActivity::loop(",
    "void ReaderActivity::render(",
    "bool ReaderActivity::handleForcedRefresh(",
    "void ReaderActivity::onEnter(",
    "void ReaderActivity::onExit(",
    "void ReaderActivity::flushReaderSession(",
)
output.write_text("\n".join(definition(source, name) for name in names))

header = (repo / "src/activities/reader/EndOfBookOptions.h").read_text()
action = re.search(r"enum class Action \{[^}]+\};", header).group(0)
output.with_name("base_action.inc").write_text(action + "\n")
