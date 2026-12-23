"""The font scan of a page draws no picture.

PageFontScan::scan_body (render_resources.rs) starts a font scan and paints the
page once to collect its glyphs. The picture painter returns first when a scan
runs. The page painter is one linked function, so without this rule each scan
is charged with a picture decode and its files.
"""

import re
from pathlib import Path

from linked import require

RUST = Path(__file__).resolve().parents[2] / "rust/crates"
BODY = "<xp_ffi::app::epub::render_resources::PageFontScan>::scan_body"
PAINT = "xp_ffi::page_render::direct::paint_current"
PAGE = "xp_core::page::render::page::<xp_ffi::page_render::Renderer<xp_ffi::page_render::direct::Direct>>"
# assets/image.rs State::render is part of PAGE. It calls these after its scan check.
SERVICES = "<xp_ffi::page_render::images::Physical as xp_core::assets::image::Services>::"
STATE = "<xp_core::assets::image::State>::"
PREMISES = (
    ("xp-ffi/src/app/epub/render_resources.rs",
     r"if !leaves\.font_begin\(&mut scope\.scan, resources\.font_owner\) { return None; } scope\.temporary_sd = temporary_sd; "
     r"let status = crate::page_render::direct::paint_current\(bytes, font, x, y, 0\); leaves\.font_finish\("),
    ("xp-ffi/src/app/epub/render_physical.rs", r"crate::font_runtime::begin\(owner\); true }"),
    ("xp-core/src/font/runtime.rs", r"\) { \(\*self\.scan\.get\(\)\)\.mode = ScanMode::Scanning; self\.clear\("),
    ("xp-core/src/font/runtime.rs", r"pub fn scanning\(&self\) -> bool { unsafe { \(\*self\.scan\.get\(\)\)\.mode == ScanMode::Scanning } }"),
    ("xp-ffi/src/page_render/direct.rs", r"target\.glyphs\.scanning = crate::font_runtime::scanning\(target\.fonts\);"),
    ("xp-ffi/src/page_render/images.rs", r"scanning: t\.scanning != 0,"),
    ("xp-core/src/assets/image.rs",
     r"pub fn render\(&mut self, path: &\[u8\], c: Config, s: &mut dyn Services\) -> u32 { if c\.scanning { return 0; }"),
)


def check_sources(texts=None):
    texts = texts or {path: " ".join((RUST / path).read_text().split()) for path, _ in PREMISES}
    for path, pattern in PREMISES:
        require(len(re.findall(pattern, texts[path])) == 1, f"Review the page font scan in {path}: {pattern}")


def edge(direct, longest):
    """Charge the page paint of a scan without the picture cache and decode."""
    check_sources()
    require(PAINT in direct.get(BODY, ()), "Missing page paint of a font scan")
    pictures = {n for n in direct[PAGE] if n.startswith((SERVICES, STATE))}
    require({SERVICES + "decode", STATE + "cache"} <= pictures, "Missing picture painter of a page")
    return {(BODY, PAINT): longest(PAINT, lambda n: direct[n] - pictures if n == PAGE else direct[n])}
