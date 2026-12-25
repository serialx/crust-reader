"""Exercise the frozen native section's row ownership with a deterministic settings catalog."""
import sys
from pathlib import Path

root, output = map(Path, sys.argv[1:])
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "reader_lifecycle"))
from extract import definition

if root.resolve() == Path(__file__).resolve().parents[2]:
    frozen = Path(__file__).parent / "native_oracle"
    section = (frozen / "SettingsActivity.methods.cpp.txt").read_text()
    header = (frozen / "SettingsActivity.methods.h.txt").read_text()
    facade = frozen / "SettingsUiActivity.cpp.txt"
else:
    settings = root / "src/activities/settings"
    section = (settings / "SettingsActivity.cpp").read_text()
    header = (settings / "SettingsActivity.h").read_text()
    facade = settings / "SettingsUiActivity.cpp"
facade = facade.read_text()
row_at = definition(header, "const SettingsUiRow* rowAt(int i) const override")
row_at = row_at.replace("rowAt(int i) const override", "SettingsActivity::rowAt(int i) const")
parts = [row_at, definition(section, "MappedInputManager::Labels SettingsActivity::footerLabels("),
         definition(section, "void SettingsActivity::rebuildSettings("),
         definition(section, "void SettingsActivity::render("),
         definition(section, "void SettingsActivity::rebuildRowItems("),
         definition(facade, "const char* SettingsUiActivity::text(")]
if "bool SettingsActivity::buildRustScene(" in section:
    parts.append(definition(section, "bool SettingsActivity::buildRustScene("))
output.write_text("\n\n".join(parts) + "\n")
