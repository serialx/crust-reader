"""Keep Home, the reader menu, the contents, Files, Library and the end page while the next screen opens.

The three Rust files that own the kept screens, the copy of the option popups, the turn of a kept list,
the renderer's record and the popup are the shipping text. The list builders and the band painter are stand-ins: a list paints its number, and each popup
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
LEND = APP / "scene/kept_list.rs"
LAYERS = APP / "scene/list/layers.rs"
LAYERED = APP / "scene/list/layered.rs"
LISTS = APP / "epub/children/list_navigation.rs"
END = APP / "epub/children/end_navigation.rs"
HOME = APP / "home/bands/navigation.rs"
CARD = APP.parent / "library/card.rs"
NEXT = APP.parent / "library/next.rs"
FAULTS = (
    ("a hidden list is kept", LISTS, "if current_source() != slot {", "if false {"),
    ("a hidden end page is kept", END, "if current_source() != slot {", "if false {"),
    ("refused options are shown live", LAYERS, "save(widget).ok_or(Refusal::Memory)?", "match save(widget) {\n"
     "                    Some(copy) => copy,\n                    None => continue,\n                }"),
    ("the widget is not copied", LAYERS, "*popup = Some(Entry::Saved(owner.raw(), selection));",
     "let _ = (owner.raw(), selection);"),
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
    ("the list draws in the wrong orientation", LEND, "    (app.epub.render_orientation)(orientation);\n", ""),
    ("the orientation stays changed", LEND, "    (app.epub.render_orientation)(current);\n", ""),
    ("a failed folder read shows no books", END, "usize::try_from(count).ok()?", "usize::try_from(count).unwrap_or(0)"),
    ("an end page of another length is lent", END, "count == commands\n", "commands != 0\n"),
    ("the end page forgets the home row", END, "view.count = count as u16 + 1;", "view.count = count as u16;"),
    ("a removed book stays on Home", HOME, "if unsafe { (self.services.recent_missing)(path.wire()) } != 0 {", "if false {"),
    ("a grid of Home is lent", HOME, "    !state.grid && state.books <= 3", "    state.books <= 3"),
    ("the names of the next books leak", CARD, "unsafe { xp_card_free(self.0) }", "()"),
)


def build(work, fault=None):
    text = record.reader(fault)
    record.shipping(work, text)

    def source(path):
        # The harness calls the owners from outside their modules.
        return re.sub(r"\bpub\((?:in [\w:]+|super|crate)\)", "pub", text(path))

    (work / "types.rs").write_text(source(work / "types.rs"))
    (work / "allocate.rs").write_text(record.definition(source(APP / "stable_owner.rs"), "pub unsafe fn allocate<T>("))
    layers = source(LAYERS)
    (work / "layers.rs").write_text(
        "#[derive(Clone, Copy)]\n" + record.definition(layers, "pub enum Entry ") +
        "\nimpl Receipt {\n" + record.definition(layers, "pub fn keep<S: Saved>(") + "\n}\n")
    (work / "layered_keep.rs").write_text(record.definition(source(LAYERED), "pub unsafe fn keep(receipt: Receipt)"))
    (work / "lend.rs").write_text(record.definition(source(LEND), "pub unsafe fn lend_recorded("))
    probe = (HERE / "probe.rs").read_text()
    labels = source(NEXT)
    card = source(CARD)
    probe += """
mod library {
    pub mod next {
        use core::{ffi::{CStr, c_char}, ptr::NonNull};
        unsafe extern "C" {
            #[link_name="xp_native_next_label_free"]
            fn xp_card_free(label: NonNull<u8>);
            fn xp_native_next_labels(folder:*const c_char, current:*const c_char, labels:*mut Option<Label>)->i32;
        }
        fn xp_card_zeroed(_:usize)->Option<NonNull<u8>> { unreachable!() }
        pub fn read_labels(folder:&CStr,current:&CStr,names:&mut Names)->i32 {
            unsafe { xp_native_next_labels(folder.as_ptr(),current.as_ptr(),names.as_mut_ptr()) }
        }
    """ + card[card.index("#[repr(transparent)]\npub struct Block"):card.index("const WORDS")] + labels[labels.index("#[repr(transparent)]"):labels.index("fn scan(")] + "}}"
    for name, path in (("kept.rs", record.KEPT), ("list_navigation.rs", LISTS),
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
    return record.run(work, HERE / "Screens.cpp", archive, fault)


if __name__ == "__main__":
    record.main(build, FAULTS)
