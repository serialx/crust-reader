"""Build-directory sources only. Expose band owners excluded by app-test."""
from pathlib import Path
import sys

root, out = map(Path, sys.argv[1:])
here = Path(__file__).parent


def write(path, text):
    path.parent.mkdir(parents=True, exist_ok=True)
    if not path.exists() or path.read_text() != text:
        path.write_text(text)


def link(name):
    path = out / name
    path.parent.mkdir(parents=True, exist_ok=True)
    if not path.exists():
        path.symlink_to(root / name)


for name in ("scripts", "src", "lib", "test", "rust/test", "rust/vendor", "rust/Cargo.toml", "rust/Cargo.lock"):
    link(name)
for crate in (root / "rust/crates").iterdir():
    if crate.name not in ("xp-ffi", "xp-core"):
        link(crate.relative_to(root))
# Observe each resolved style after ligature expansion and before a mini hit
# can bypass I/O. Keep all other core files linked to the checkout.
pool = Path("rust/crates/xp-core/src/sdfont/pool.rs")
for directory in (pool.parents[2], pool.parents[1], pool.parent):
    for item in (root / directory).iterdir():
        name = item.relative_to(root)
        if name != pool and name not in pool.parents:
            link(name)
src = (root / pool).read_text()
anchor = "let mut result = unsafe { self.prewarm_style(style, cps, metadata, kern, accumulate) };"
assert src.count(anchor) == 1
write(out / pool, src.replace(anchor, """
            if !metadata {
                extern "C" { fn guard_batch(face: *mut c_void, cps: *const u32, len: usize); }
                unsafe { guard_batch((*self.resident(style)).stub.glyph_miss_ctx, cps.as_ptr(), cps.len()) };
            }
            """ + anchor))

ffi = Path("rust/crates/xp-ffi")
for item in ("Cargo.toml", "build.rs", "include"):
    link(ffi / item)
children = ffi / "src/app/epub/children"
for path in (root / ffi / "src").rglob("*.rs"):
    rel = path.relative_to(root)
    src = path.read_text()
    if rel == ffi / "src/app/epub/render_resources/renderer.rs":
        suffix = "\n))]\npub(in crate::app::epub) use bands::source_lost;"
        src = src.replace('not(feature = "app-test")' + suffix, 'feature = "app-test"' + suffix)
    if rel == children / "toolbar_owner/test_leaves.rs":
        # The SD catalog replaces this legacy callback.
        src = "".join(line for line in src.splitlines(True) if not line.strip().startswith("font_sizes("))
    if rel == ffi / "src/page_render/gray.rs":
        anchor = "let glyph = (*paint.source.font).decode(p.glyph);"
        assert src.count(anchor) == 1
        src = src.replace(anchor, """let data = &*paint.source.font;
        if !data.glyph_miss_ctx.is_null() && crate::font::xp_font_coverage(data, p.codepoint) {
            crate::font_runtime::screen::trace::placed(font, (data.glyph_miss_ctx.addr() & 3) as u8, p.codepoint);
        }
        """ + anchor)
    if rel == ffi / "src/app/scene.rs":
        # The list painter needs the panel. The dictionary publication needs only its row types.
        listing = (path.parent / "scene/list.rs").read_text()
        types = listing[listing.index("type Raw"):listing.index("    fn freeink_x3_abandon_band")] + "}\n"
        src += "\npub(super) mod list {\nuse core::ffi::c_void;\n" + types + "}\n"
    if rel == ffi / "src/app/epub/render_resources.rs":
        labels = "\n))]\n#[derive(Clone, Copy, Default)]\n#[repr(C)]\npub(in crate::app) struct ActionLabels {"
        assert src.count('not(feature = "app-test")' + labels) == 1
        src = src.replace('not(feature = "app-test")' + labels, 'feature = "app-test"' + labels)
    if rel.parent == children:
        if path.name in ("mod.rs", "selection_scene.rs", "lookup_view.rs", "definition_view.rs",
                         "selection_owned.rs", "footnote.rs"):
            src = src.replace('not(feature = "app-test")', 'feature = "app-test"')
        if path.name == "mod.rs":
            src = src.replace('#[cfg(feature = "app-test")]\npub(in crate::app) mod text;', '#[cfg(not(feature = "app-test"))]\npub(in crate::app) mod text;')
            # Only the generated host callback module needs unsafe code.
            src += "\n#[allow(unsafe_code)]\nmod guard;\n"
        if path.name in ("definition_bands.rs", "dictionary_redraw.rs", "publication_physical.rs"):
            src = src.replace("app::app()", "crate::app::app()").replace("crate::crate::", "crate::")
            src = src.replace("crate::app::app()", "super::super::guard::bindings()")
        if path.name == "definition_bands.rs":
            # Require the shipping sampler and battery-first phase before substituting
            # the frozen sample that ReaderStatusReadings checks against that sampler.
            call = "leaves.sample_status_facts(&mut facts, crate::app::epub::abi::StatusPhase::XtcCommit);"
            assert src.count(call) == 1
            src = src.replace(call, """
                extern "C" { fn guard_definition_sample(out: *mut xp_ui::reader::status::Facts); }
                guard_definition_sample(&mut facts);
            """)
        if path.name == "definition_physical.rs":
            src = src.replace("#[cfg(test)]", "")
    if rel == ffi / "src/app/mod.rs":
        src = src.replace("#[cfg(test)]\nmod test_resources;", "mod test_resources;")
    if path.name == "home_books.rs":
        src = src.replace("#[cfg(test)]\npub(super) mod tests", "pub(super) mod tests")
        src = src.replace("use alloc::{boxed::Box, vec};", "#[cfg(test)] use alloc::{boxed::Box, vec};")
    write(out / rel, src)

toolbar = (root / children / "toolbar_owner/tests.rs").read_text()
helpers = toolbar[toolbar.index('unsafe extern "C" fn theme('):toolbar.index("fn render(")]
write(out / children / "guard.rs", (here / "guard.rs").read_text() + "\n" + helpers)

# Use the same extraction helper as the other chrome fixtures. The host HAL
# only supplies relative grayscale, so the absolute capability is always off.
util = root / "src/activities/util"
reader = root / "src/activities/reader"
hints = (util / "ViewerHints.cpp").read_text()
band = (reader / "DefinitionBand.cpp").read_text()
parts = [hints[hints.index("namespace {"):hints.rindex("#endif")].replace("mappedInputManager", "mappedInput"),
         band[band.index("struct DefinitionBand {"):band.rindex("#endif")]]
# Use the same frozen commit phase as status_readings.cpp. The production
# sampler now lives in Rust and is excluded from the app-test archive.
parent = (here.parent / "status_parent.inc").read_text()
sample = parent.split("auto sampleClock = [&] {", 1)[1].rsplit("}", 1)[0]
parts.append("""extern "C" void guard_definition_sample(XpEpubStatusFacts* out) {
  constexpr auto phase = XP_EPUB_STATUS_XTC_COMMIT;
  auto sampleClock = [&] {""" + sample + "\n}")
write(out / "owners.inc", "\n".join(parts))
