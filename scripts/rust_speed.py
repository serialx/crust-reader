"""Regenerate Rust speed attributes from the measured profiles in rust_speed.tsv."""

import argparse
import csv
from collections import Counter, defaultdict
from pathlib import Path
import re
import sys

PROFILE = Path(__file__).with_suffix(".tsv")
CRATES = PROFILE.parents[1] / "rust/crates"
MARK = "#[optimize(speed)]"


# Preserve the selected call boundaries for the X3 stack and image profiles.
RESIDENT_INDEX = (CRATES / "xp-core/src/sdfont/pool.rs", "pub(super) unsafe fn index(&self, cp: u32) -> Option<u32> {")
INPUT_SOURCES = (CRATES / "xp-ffi/src/app/epub/input_ports.rs", "fn input_sources(&self) -> &'static Services {")
INLINE = {
    RESIDENT_INDEX: "never",
    INPUT_SOURCES: "always",
    (CRATES / "xp-core/src/font/mod.rs", 'pub fn solid_metrics(cp: u32, ascender: i32, em_advance: Option<u16>) -> Glyph {'): "never",
    (CRATES / "xp-core/src/image/span.rs", 'fn portrait<const REVERSE: bool>('): "always",
    (CRATES / "xp-core/src/inflate/miniz/src/inflate/core.rs", 'fn decompress_fast<T: HuffmanStorage, O: Output>('): "never",
    (CRATES / "xp-core/src/textm/mod.rs", 'fn advance_pair<F: FontFace>('): "never",
    (CRATES / "xp-ffi/src/app/abi.rs", 'pub fn new(kind: LaunchKind, payload: LaunchPayload) -> Self {'): "always",
    (CRATES / "xp-ffi/src/font.rs", 'unsafe fn resident(data: *const FontData, cp: u32) -> *const c_void {'): "never",
    (CRATES / "xp-ffi/src/font.rs", 'pub unsafe extern "C" fn xp_font_lookup(data: *const FontData, cp: u32) -> *const c_void {'): "never",
    (CRATES / "xp-ffi/src/font.rs", 'pub unsafe extern "C" fn xp_font_coverage(data: *const FontData, cp: u32) -> bool {'): "never",
    (CRATES / "xp-ffi/src/json_value.rs", 'pub fn unique_members('): "never",
    (CRATES / "xp-ui/src/app/mod.rs", 'fn exit_current(&self, services: &impl Services<A>) {'): "never",
    (CRATES / "xp-ui/src/app/mod.rs", 'fn exit_parents(&self, services: &impl Services<A>) {'): "never",
    (CRATES / "xp-ui/src/app/mod.rs", 'fn pop(&self, services: &impl Services<A>) {'): "never",
    (CRATES / "xp-ui/src/boot/mod.rs", 'fn xtc_bytes('): "never",
}


def selections():
    selected = defaultdict(Counter)
    with PROFILE.open(encoding="utf-8") as source:
        for row in csv.DictReader(source, delimiter="\t"):
            peak = max(float(row["control_pct"]), float(row["size_pct"]))
            if (
                peak >= 0.3
                or float(row["targeted_pct"]) >= 0.05
                or float(row["delta_pct"]) >= 0.05
                or row["decoder"] == "yes"
            ):
                selected[CRATES / row["path"]][row["declaration"]] += 1
    # The profiled input getter was split into an inlined hit and a cold initializer.
    del selected[INPUT_SOURCES[0]][INPUT_SOURCES[1]]
    # The native plan adds a width bound. Record is Copy on the device.
    plan = selected[CRATES / "xp-ffi/src/ui_plan.rs"]
    put = "fn put<T: Copy>(&mut self, tail: &mut Tail, value: T, budget: usize) -> Option<u16> {"
    plan[put.replace("T: Copy", "T: Record")] = plan.pop(put)
    # The profiled scan now lives in capture. from_fonts is its wrapper.
    glyphs = selected[CRATES / "xp-ffi/src/app/status_glyphs.rs"]
    del glyphs["pub(crate) unsafe fn from_fonts(fonts: *const Owner, id: i32) -> Option<Box<Self>> {"]
    glyphs["pub(crate) unsafe fn capture(fonts: *const Owner, id: i32, clock: bool) -> Option<Box<Self>> {"] = 1
    # Width and two-axis measurements now have separate wrappers for the same hot loop.
    selected[CRATES / "xp-core/src/textm/mod.rs"]["fn dimensions_stream("] = 1
    # Keep these stack frames within the linked X3 route limits.
    for path, declaration in (
        ("xp-core/src/textm/native.rs", "fn shape<T>("),
        ("xp-ffi/src/app/mod.rs", "fn enter(&self, target: Target) {"),
        ("xp-ffi/src/app/mod.rs", "fn deliver_result(&self, parent: Target, result: ActivityResult) {"),
        ("xp-ui/src/app/mod.rs", "pub fn drain(&self, services: &impl Services<A>) -> bool {"),
        ("xp-layout/src/chapter/assembly/table.rs", "fn layout_row<S: Sink<Payload = B>>("),
        ("xp-ffi/src/font.rs", 'pub unsafe extern "C" fn xp_font_metrics('),
    ):
        selected[CRATES / path][declaration] = 1
    return selected


def generate(path, source, expected):
    lines = []
    found = Counter()
    inlines = {decl: mode for (file, decl), mode in INLINE.items() if file == path}
    for line in source.splitlines(keepends=True):
        if line.strip() == MARK:
            continue
        if re.search(r"#\s*\[\s*optimize\s*\(\s*speed\s*\)", line):
            sys.exit(f"{path}: put each {MARK} on its own line")
        declaration = line.strip()
        indent = line[:len(line) - len(line.lstrip())]
        if declaration in inlines:
            if lines and lines[-1].strip() in ("#[inline(never)]", "#[inline(always)]"):
                lines.pop()
            lines.append(f"{indent}#[inline({inlines.pop(declaration)})]\n")
        if declaration in expected:
            found[declaration] += 1
            # Keep the measured order of attributes on the shared SD font lookup.
            if (path, declaration) == RESIDENT_INDEX:
                lines.insert(-1, f"{indent}{MARK}\n")
            else:
                lines.append(f"{indent}{MARK}\n")
        lines.append(line)
    if inlines:
        sys.exit(f"{path}: update INLINE for changed declarations: {list(inlines)}")
    if found != expected:
        sys.exit(f"{path}: update {PROFILE.name} for changed declarations: {expected - found or found - expected}")
    return "".join(lines)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="fail on drift without writing files")
    args = parser.parse_args()
    selected = selections()
    changes = {}
    for path in sorted(set(CRATES.glob("xp-*/src/**/*.rs")) | set(selected) | {file for file, _ in INLINE}):
        source = path.read_text(encoding="utf-8")
        result = generate(path, source, selected.get(path, Counter()))
        if result != source:
            changes[path] = result
    for path, result in changes.items():
        print(path.relative_to(CRATES))
        if not args.check:
            path.write_text(result, encoding="utf-8")
    if args.check and changes:
        sys.exit("Rust speed attributes differ. Run python3 scripts/rust_speed.py")


if __name__ == "__main__":
    main()
