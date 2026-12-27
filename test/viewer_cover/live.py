"""Build the Rust publication body with the same stationary file loans for both oracles."""
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FFI = ROOT / "rust/crates/xp-ffi/src"


def span(text, start, stop):
    pos = text.index(start)
    return text[pos:text.index(stop, pos)]


def prepare(out):
    card = (FFI / "library/card.rs").read_text()
    sd = (FFI / "hal/sd.rs").read_text()
    bitmap = (FFI / "bitmap.rs").read_text()
    bmp = (ROOT / "rust/crates/xp-core/src/gif/decoder/bmp.rs").read_text()
    publication = (FFI / "app/viewer/device/publication.rs").read_text()
    (out / "publication.rs").write_text(publication)
    (out / "loans.rs").write_text("""
extern crate self as xp_core;
mod publication;
mod gif { pub mod bmp {
""" + span(bmp, "pub fn bmp_header(", "/// The source part") + """
}}
mod bitmap {
    use core::ffi::{c_char, c_void};
""" + span(bitmap, "type Raw =", "/// Gray levels") +
        span(bitmap, "pub(crate) struct Hal(", "impl xp_core::image::bmp::File") +
        span(bitmap, "#[repr(C)]\npub(crate) struct Slot(", "/// A BMP") + """
}
mod library { pub mod card {
    use core::ptr::NonNull;
    unsafe extern "C" {
""" + span(card, "    safe fn xp_card_zeroed", "    pub(super) safe fn xp_card_error") +
        span(card, "}\n\n#[repr(transparent)]\npub(crate) struct Block", "const WORDS:") + """
}}
mod font_sd {
    unsafe extern "C" {
        pub(crate) fn xp_native_sd_handle_init(slot: *mut crate::bitmap::Slot);
    }
}
mod hal { pub mod sd {
    use core::ffi::{c_char, CStr};
    use crate::bitmap::Slot;
    unsafe extern "C" {
""" + span(sd, "    pub(crate) fn xp_web_sd_create(", "pub(crate) fn ensure(") + """
}}
""")
    native = (ROOT / "lib/GfxRenderer/Bitmap.cpp").read_text()
    storage = (ROOT / "lib/hal/WebStorage.cpp").read_text()
    library = (ROOT / "lib/LibraryIndex/LibraryCard.cpp").read_text()
    (out / "loans.inc").write_text("""
static_assert(sizeof(HalFile) <= 40 * sizeof(uintptr_t));
using XpSdFileSlot = HalFile;
HalFile& file(HalFile* slot) { return *slot; }
extern "C" {
void xp_native_sd_handle_init(HalFile* slot) { new (slot) HalFile(); }
""" + span(native, "bool xp_native_bitmap_open(", "bool xp_native_bitmap_is_open(") +
        span(native, "int xp_native_bitmap_read(", "uint64_t xp_native_bitmap_size(") +
        native[native.index("static const char* errorName("):native.rindex("}")] +
        span(storage, "bool xp_web_sd_create(", "bool xp_web_sd_exclusive(") +
        span(storage, "size_t xp_web_sd_size(", "bool xp_web_sd_next(") +
        span(storage, "bool xp_web_sd_close(", "// The SDK") +
        span(storage, "bool xp_web_sd_remove(", "void xp_web_sd_ensure(") +
        span(storage, "bool xp_web_sd_exists(", "bool xp_web_sd_directory(") +
        span(library, "uint8_t* xp_card_zeroed(", "void xp_card_error(") + """
}
""")
