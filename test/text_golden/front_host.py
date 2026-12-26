"""Enable the firmware plan branch in a host copy. No host bytes live in flash."""
from pathlib import Path
import sys

from plan_host import record_ui_text

root, out = map(Path, sys.argv[1:])


def link(name):
    path = out / name
    path.parent.mkdir(parents=True, exist_ok=True)
    if not path.exists():
        path.symlink_to(root / name)


for item in ("scripts", "src", "lib", "test", "rust/test", "rust/vendor", "rust/Cargo.toml", "rust/Cargo.lock"):
    link(item)
ffi = Path("rust/crates/xp-ffi")
for folder, skip in ((ffi.parent, "xp-ffi"), (ffi, "src"), (ffi / "src", "text_run.rs")):
    for entry in (root / folder).iterdir():
        if entry.name != skip:
            link(folder / entry.name)

run = ffi / "src/text_run.rs"
source = record_ui_text((root / run).read_text())
if not (out / run).exists() or (out / run).read_text() != source:
    (out / run).write_text(source)
