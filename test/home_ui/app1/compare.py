"""Use the original Home callbacks as an independent trace oracle."""
from pathlib import Path
import random
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
TEST = HERE.parents[1]
sys.path.insert(0, str(TEST / "reader_lifecycle"))
from test_popup_resource import native_leaf


def main(out):
    original = (HERE / "RustAppResources.cpp.txt").read_text()
    leaves = "\n".join(f"auto {name} = {native_leaf(original, name)};"
                       for name in ("library_count", "library_row", "polygon_draw"))
    src = (HERE / "oracle.cpp").read_text().replace("// ORIGINALS", leaves)
    fixture = (TEST / "section_golden/goldens/assembly-carry.txt").read_bytes()
    rng = random.Random(31)
    cases = []
    for paint in range(256):
        for fault in range(5):
            coords = [rng.randrange(-32768, 32768) for _ in range(4)]
            cases.append([*coords, paint, fault])
            cases.append([*fixture[paint:paint + 4], paint, fault])
    data = "".join(" ".join(map(str, row)) + "\n" for row in cases).encode()
    rust = out / "probe"
    subprocess.run(["rustc", "--edition=2021", HERE / "probe.rs", "-o", rust], check=True)
    actual = subprocess.check_output([rust], input=data)

    def compare(source):
        binary = out / "oracle"
        subprocess.run(["c++", "-std=c++20", "-x", "c++", "-", "-o", binary],
                       input=source.encode(), check=True)
        return subprocess.check_output([binary], input=data) == actual

    assert compare(src)
    for before, after in [("paint != 1", "paint == 1"), ("file.seekSet(offset)", "true"),
                          ("file.isOpen()", "true"), ("!= static_cast<int>(length)", "< static_cast<int>(length) - 1")]:
        assert not compare(src.replace(before, after)), before
    print(f"{len(cases)} traces matched, four planted faults rejected")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        main(Path(directory))
