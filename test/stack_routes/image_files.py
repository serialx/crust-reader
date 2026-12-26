"""File operations of the image decoder that carry no path.

Physical::scalar sends one FileOp and a null path to the native file switch
(ImageBlock.cpp). The linked graph has one edge into that switch, so each clock
read or seek is charged with a file open. No caller asks scalar to open, create,
find or remove a file. Charge that one edge without those calls.
"""

import re
from pathlib import Path

from linked import require

ROOT = Path(__file__).resolve().parents[2]
RUST = ROOT / "rust/crates/xp-ffi/src"
IMAGES = RUST / "page_render/images.rs"
NATIVE_SOURCE = ROOT / "lib/Epub/Epub/blocks/ImageBlock.cpp"
SCALAR = "<xp_ffi::page_render::images::Physical>::scalar"
SWITCH = "xp_native_page_image_file"
# FileOp name: native operation and the storage call that takes the path.
PATHS = {
    "Open": ("OPEN", "openPagePicture"), "OpenPng": ("OPEN_PNG", "openPagePicture"),
    "OpenGif": ("OPEN_GIF", "openPagePicture"), "OpenWrite": ("OPEN_WRITE", "openFileForWrite"),
    "OpenCacheWrite": ("OPEN_CACHE_WRITE", "openFileForWrite"), "Exists": ("EXISTS", "exists"),
    "Remove": ("REMOVE", "remove"),
}
# Details and chapter probes use the ordinary open on the same two path arms.
ORDINARY = {"OPEN_PNG", "OPEN_GIF"}
STORAGE = {call for _, call in PATHS.values()} | {"openFileForRead"}
BODY = ("fn scalar(&mut self, op: FileOp, value: usize) -> usize { unsafe { xp_native_page_image_file( "
        "self.file.as_mut().pointer(), op, ptr::null(), ptr::null_mut(), value, ) } }")


def check_sources(rust=None, native=None):
    """No scalar call names a path operation, and only those cases use Storage."""
    if rust is None:
        rust = {str(p.relative_to(RUST)): p.read_text() for p in [IMAGES, *IMAGES.with_suffix("").rglob("*.rs")]}
        native = NATIVE_SOURCE.read_text()
    require(sum(" ".join(text.split()).count(BODY) for text in rust.values()) == 1, "Review Physical::scalar")
    operations = set()
    for path, text in rust.items():
        # The definition above is the only other use of the name.
        text = re.sub(r"//.*", "", text)
        uses = re.findall(r"\bscalar\b(?!\(&mut self, op: FileOp)([^;{]{0,40})", text)
        for use in uses:
            operation = re.match(r"\(\s*FileOp::(\w+)\s*,", use)
            require(operation, f"Review a scalar call in {path}: {use.strip()}")
            require(operation[1] not in PATHS, f"scalar gets a path operation in {path}: {operation[1]}")
            operations.add(operation[1])
    require(operations, "Missing scalar calls")
    body = native[native.index('size_t ' + SWITCH + "("):]
    body = body[:body.index("\n}\n")]
    cases = re.findall(r"case XP_IMAGE_FILE_(\w+):((?:(?!\n    case ).)*)", body, re.S)
    require(cases and "default:" not in body and body.count("Storage.") == len(PATHS) + len(ORDINARY),
            "Review the native image file switch")
    found = {name: re.findall(r"Storage\.(\w+)\(", code) for name, code in cases if "Storage." in code}
    expected = {name: ["openFileForRead", call] if name in ORDINARY else [call] for name, call in PATHS.values()}
    require(found == expected, f"Review path operations: {found}")
    for name, code in cases:
        require("return" in code or "break" in code, f"Review fall-through after {name}")
    return operations


def children(direct):
    """The calls of the native switch that a null-path operation can make."""
    require(direct.get(SCALAR) == {SWITCH}, "Review the calls of Physical::scalar")
    unused = {n for n in direct[SWITCH] if any(n.startswith(f"HalStorage::{call}(") for call in STORAGE)}
    require(len(unused) == len(STORAGE), f"Review storage calls: {sorted(unused)}")
    return direct[SWITCH] - unused
