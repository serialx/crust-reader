"""Compile the native list path against the same recorder and font controls as Rust."""
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "test/reader_lifecycle"))
from test_popup_resource import definition

base = ROOT / "src/components/ListBandPresentation"
header = base.with_suffix(".h").read_text()
source = base.with_suffix(".cpp").read_text()
parts = [definition(header, "class UiPlanMetrics {") + ";"]
parts.append(definition(header, "void accountUnderlay(").replace(
    "void accountUnderlay", "void ListBandPresentation::accountUnderlay"))
start = source.index("constexpr size_t planArrayOverhead")
parts.append(source[start:source.index(";", start) + 1])
parts.append(definition(source, "size_t ListBandPresentation::planBytes("))
parts.append(definition(source, "const XpUiCommand* ListBandPresentation::collectedResource("))
for method in ("collect", "stamp", "recordList", "freezeResources"):
    parts.append(definition(source, f"bool ListBandPresentation::{method}("))
Path("native.inc").write_text("\n".join(parts))
