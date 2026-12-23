"""Run the stored list callback for Files and Library in both build profiles."""
from pathlib import Path
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(HERE.parent))
from p15.check import build, definition, replace_once


def library(work, fake):
    """Use the production Library leaves and header loan over a small header painter."""
    source = (ROOT / "src/activities/library/LibraryPhysical.cpp").read_text()
    (work / "library.inc").write_text("\n".join(
        definition(source, "bool " + name + "(") for name in ("describeLibraryLeaf", "freezeLibraryHeader")))
    return replace_once(fake, "bool install() {", """
      HeaderSample sample{81};
      const HeaderSample& headerSample() const { return sample; }
      const HeaderSample* savedHeader() const { return history->source.owner && saved ? &sample : nullptr; }
      bool saved = false;
      template <class Paint> bool captureHeader(Paint paint, void* owner, const XpUiCommand& c, XpUiRect clip) {
        paint(owner, nullptr, &c, clip);
        return scenario != "header";
      }
      bool install() {""")


if __name__ == "__main__":
    # The records of Files and Library also exist in the simple-band-compare profile.
    for compare in (False, True):
        with TemporaryDirectory() as directory:
            build(Path(directory), HERE / "Shelf.cpp", library, compare)
