"""Bind the shipping sensor and mapping leaves to the pixel fixture's HAL."""
from pathlib import Path
import sys

root, out = map(Path, sys.argv[1:])
sys.path.insert(0, str(root / "test/reader_lifecycle"))
from extract import definition

app = (root / "src/activities/RustAppResources.cpp").read_text()
leaves = (root / "src/components/ListLeaves.cpp").read_text()
out.write_text("\n".join([
    definition(app, "static void sampleButtonHints("),
    definition(leaves, 'extern "C" void xp_native_list_status('),
    definition(leaves, 'extern "C" uint8_t xp_native_list_style('),
    definition(leaves, 'extern "C" void xp_native_list_scope_begin('),
    definition(leaves, 'extern "C" void xp_native_list_scope_end('),
]))

