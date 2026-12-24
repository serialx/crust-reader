"""Keep Home, the reader menu, the contents, Files, Library and the end page while the next screen opens.

The four Rust files that own the kept screens, the renderer's record and the popup are the shipping
text. The list builders and the band painter are stand-ins: a list paints its number, and each popup
of its receipt adds one. Every allocation of a handoff is refused in turn.
With --faults, also check that seeded defects in the shipping text fail.
"""
import os
from pathlib import Path
import re
import subprocess
import sys

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(HERE.parent))
from kept import check as record  # noqa: E402
from kept.check import library, replace_once  # noqa: E402

APP = ROOT / "rust/crates/xp-ffi/src/app"
COPY = APP / "epub/kept_list.rs"
LISTS = APP / "epub/children/list_navigation.rs"
END = APP / "epub/children/end_navigation.rs"
HOME = APP / "home/bands/navigation.rs"
FAULTS = (
    ("a hidden list is kept", LISTS, "if current_source() != slot {", "if false {"),
    ("a hidden end page is kept", END, "if current_source() != slot {", "if false {"),
    ("refused options are shown live", COPY, "SavedOptions::of(popup.operand)?", "match SavedOptions::of(popup.operand) {\n"
     "                    Some(copy) => copy,\n                    None => continue,\n                }"),
    ("the widget is not copied", COPY, "popup.operand = options.raw();", "let _ = options.raw();"),
    ("a refused screen keeps the popup above it", LISTS, "if !end {", "if false {"),
    ("refused options drop the popup above", LISTS, "layered::keep(receipt) else {\n",
     "layered::keep(receipt) else {\n            xp_native_source_forget(slot.cast_mut());\n"),
    ("a refused end page drops the popup above", LISTS, "if !end {", "if true {"),
    ("refused options leave the kept screen before", LISTS, "layered::keep(receipt) else {\n            return forget_kept();",
     "layered::keep(receipt) else {\n            return;"),
    ("a refusal leaves the kept screen before", LISTS, "            return forget_kept();\n        };\n        if files",
     "            return;\n        };\n        if files"),
    ("the popups of a kept list are published", LISTS, "again.give(receipt, false, rows)", "again.give(receipt, true, rows)"),
    ("a reader list turns with the next screen", LISTS, "kept_list::lend_recorded(screen.orientation,",
     "kept_list::lend_recorded(target().glyphs.orientation,"),
    ("a refused book path is ignored", END, "return forget_kept();", "return;"),
    ("a refused Home takes the paths", HOME, "            memo::keep(&(*slot.as_ptr()).memo, &OPERATIONS, || {\n"
     "                Navigation::take(home, widths)\n            })",
     "            let value = Navigation::take(home, widths);\n"
     "            memo::keep(&(*slot.as_ptr()).memo, &OPERATIONS, || value)"),
    ("a kept Home keeps masks", HOME, "        home.release_masks();\n", ""),
    ("another number of commands is lent", HOME, "count != receipt.commands", "false"),
    ("a released Files list is still found", LISTS, "    if LOADING.load(Ordering::Relaxed) == operands(head) {",
     "    if false {"),
    ("Files reads its old rows for ever", LISTS, "LOADING.store(operands(screen.source().cast()), Ordering::Relaxed);", ""),
    ("the kept list leaks", LISTS, "    kept::destroy::<Kept>(head)", "    let _ = head;"),
    ("the kept Home leaks", HOME, "    kept::destroy::<Kept<Navigation>>(head)", "    let _ = head;"),
    ("the list draws in the wrong orientation", COPY, "    xp_native_sleep_orientation(screen.orientation);\n", ""),
    ("the orientation stays changed", COPY, "    xp_native_sleep_orientation(current);\n", ""),
    ("a failed folder read shows no books", END, "usize::try_from(count).ok()?", "usize::try_from(count).unwrap_or(0)"),
    ("an end page of another length is lent", END, "count == commands\n", "commands != 0\n"),
    ("the end page forgets the home row", END, "view.count = count as u16 + 1;", "view.count = count as u16;"),
    ("a removed book stays on Home", HOME, "if unsafe { (self.services.recent_missing)(path.wire()) } != 0 {", "if false {"),
    ("a grid of Home is lent", HOME, "    !state.grid && state.books <= 3", "    state.books <= 3"),
    ("the names of the next books leak", END, "unsafe { xp_native_next_label_free(name.as_ptr()) };", "let _ = name;"),
)


def build(work, fault=None):
    text = record.reader(fault)
    record.shipping(work, text)

    def source(path):
        # The harness calls the owners from outside their modules.
        return re.sub(r"\bpub\((?:in [\w:]+|super|crate)\)", "pub", text(path))

    (work / "types.rs").write_text(source(work / "types.rs"))
    (work / "allocate.rs").write_text(record.definition(source(APP / "stable_owner.rs"), "pub unsafe fn allocate<T>("))
    probe = (HERE / "probe.rs").read_text()
    for name, path in (("kept.rs", record.KEPT), ("kept_list.rs", COPY), ("list_navigation.rs", LISTS),
                       ("end_navigation.rs", END)):
        (work / name).write_text(source(path))
        probe = replace_once(probe, f'#[path = "/{name}"]', f'#[path = "{work / name}"]')
    # The stand-ins of home/bands.rs are its parent, without the names that it does not use.
    (work / "home.rs").write_text(replace_once(source(HOME), "use super::*;\n", ""))
    (work / "probe.rs").write_text(probe)
    env = {**os.environ, "WORK": str(work)}
    rustc = ["rustc", "--edition=2021", "-Cpanic=abort", "-Awarnings"]
    subprocess.run([*rustc, "--crate-type=rlib", "--crate-name=xp_ui", HERE / "xp_ui.rs", "-o", work / "libxp_ui.rlib"],
                   check=True, cwd=ROOT / "rust", env=env)
    archive = work / "probe.a"
    subprocess.run([*rustc, "--crate-type=staticlib", "--extern", f"xp_ui={work / 'libxp_ui.rlib'}",
                    *library(work, text),
                    work / "probe.rs", "-o", archive], check=True, cwd=ROOT / "rust", env=env)
    return record.run(work, HERE / "Screens.cpp", archive)


if __name__ == "__main__":
    record.main(build, FAULTS)
