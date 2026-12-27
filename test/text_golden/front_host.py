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
        if entry.name != skip and entry != root / ffi / "src/app":
            link(folder / entry.name)

run = ffi / "src/text_run.rs"
source = record_ui_text((root / run).read_text())
if not (out / run).exists() or (out / run).read_text() != source:
    (out / run).write_text(source)

# Keep the real header, its sampling cache and its scratch allocation. App-test
# normally excludes these leaves. Publish one test entry in the host copy only.
here = Path(__file__).parent
sys.path.insert(0, str(here.parent / "reader_lifecycle"))
from extract import definition

app = ffi / "src/app"
if (out / app).is_symlink():  # previous front_host layout
    (out / app).unlink()
for entry in (root / app).iterdir():
    if entry.name != "mod.rs":
        link(entry.relative_to(root))


def write(name, text):
    path = out / app / name
    if not path.exists() or path.read_text() != text:
        path.write_text(text)


write("mod.rs", (root / app / "mod.rs").read_text() + "\n#[allow(dead_code, unsafe_code)] mod draw_header;\n")
leaves = (root / app / "scene/list/leaves.rs").read_text()
# Include helper functions split out by stack work, all the way to the next leaf.
paint = leaves[leaves.index("pub(in crate::app) enum Source"):leaves.index("unsafe fn footer(")]
paint = paint[:paint.rindex("}") + 1]
paint = paint.replace("crate::app::library_list::session::HeaderHits", "HeaderHits")
paint = paint.replace("crate::app::app()", "bindings()").replace("crate::app::stable_owner", "stable_owner")
listing = (root / app / "epub/children/list.rs").read_text()
library = (root / app / "library_list/session/paint.rs").read_text()
home = (root / app / "home_platform.rs").read_text()
operations = (root / app / "home_platform/operations.rs").read_text()
write("draw_header.rs", "\n".join([
    (here / "draw_header.rs").read_text(),
    "#[repr(C)] #[derive(Clone, Copy, Default)]",
    definition(listing, "pub(in crate::app) struct HeaderSample"),
    definition(library, "pub(in crate::app) struct HeaderHits"),
    definition(leaves, "pub(in crate::app) struct Header"),
    definition(leaves, "impl Header"),
    definition(leaves, "pub(super) unsafe fn terminated"),
    leaves[leaves.index("type Scope ="):leaves.index("/// Record one leaf")],
    paint,
    'extern "C" { static XP_HOME_ICONS: [*const u8; 7]; }',
    home[home.index("pub(super) enum Art"):home.index("pub(super) fn book(")],
    "mod operations {" + definition(operations, "pub(super) fn ribbon(") + "}",
]))
