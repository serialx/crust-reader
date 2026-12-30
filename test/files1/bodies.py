"""Same Rust scan and native ABI over a scripted HAL and the public Mac card."""
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

from check import HERE, ROOT, SRC, scan_sources

SIM = ROOT / "rust/crates/crust-sim"
sys.path.insert(0, str(SIM))
import card
import kit


def compare(work, disk, sdfat):
    (work / "library").mkdir()
    for name in ("card.rs", "cache.rs"):
        shutil.copy(SRC / "library" / name, work / "library")
    shutil.copy(HERE / "bodies.rs", work)
    scan_sources(work)
    # I18n.h uses a quoted include, so a firmware header beside it would win
    # even with the host keys first on the include path. Isolate the wrapper.
    keys = disk.parent / "xp-ffi-host-i18n"
    if not (keys / "I18nKeys.h").is_file():
        raise FileNotFoundError(keys / "I18nKeys.h")
    shutil.copy(ROOT / "lib/I18n/I18n.h", work)
    cxx = [*kit.board_flags(work, keys), f"-I{kit.NATIVE}", f"-I{ROOT}/src/util"]

    def build(source):
        return kit.compile_object(cxx, source, work)

    leaves = [build(HERE / "events.cpp"), build(ROOT / "lib/FsHelpers/FsHelpers.cpp"),
              build(kit.NATIVE / "resources.cpp"),
              build(ROOT / "src/CrossPointSettings.cpp")]
    image = work / "seed.img"
    before, _, _ = card.restore(image, "boot")
    for name, objects in [("device", [build(HERE / "device.cpp")]),
                          ("mac", [build(kit.NATIVE / "folders.cpp"), disk, sdfat])]:
        binary = work / name
        links = [arg for obj in leaves + objects for arg in ("-C", f"link-arg={obj}")]
        subprocess.run(["rustc", "--edition=2021", work / "bodies.rs", *links,
                        "-C", "link-arg=-lc++", "-o", binary], cwd=ROOT / "rust", check=True)
        result = subprocess.run([binary], cwd=work, stdout=subprocess.PIPE, text=True)
        events = [line for line in result.stdout.splitlines() if line.startswith("event ")]
        if result.returncode or events != (HERE / "bodies.txt").read_text().splitlines():
            raise AssertionError(f"{name} trace mismatch:\n" + "\n".join(events))
    if card.inventory(image) != {"/.crosspoint/moved.json": before[card.SETTINGS]}:
        raise AssertionError("unexpected card bytes after rename, remove and tree removal")
    print("device and Mac card transcripts matched, final files checked")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        compare(Path(tmp), *map(Path, sys.argv[1:]))
