"""Guard the Files family, including bare operations in the C3 build."""
from pathlib import Path
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from family_border import SAFE, SESSION, run

CONFIG = dict(
    groups={
        SESSION: ("rust/crates/xp-ffi/src/app/files/", "rust/crates/xp-ffi/src/app/files.rs"),
        SAFE: ("rust/crates/xp-ui/src/home/file.rs", "rust/crates/xp-ui/src/home/file_view.rs",
               "rust/crates/crust-app/src/files", "rust/crates/crust-files/src/"),
    },
    callers={"Files", "Viewer", "Library", "Home", "recorded lists", "reader", "Home tests"},
    kernel_count=13,
    ceilings={
        SESSION: (77, 0, 1, 21, 24, 180, 40),
        "broad": (77, 0, 1, 21, 24, 180, 40),
        SAFE: (0, 0, 0, 0, 0, 0, 0),
    },
)


if __name__ == "__main__":
    run(HERE, CONFIG, compiler=True)
