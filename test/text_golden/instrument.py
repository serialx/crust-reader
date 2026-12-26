"""Add observers to a build-directory copy; never replace measurement/drawing logic."""
import pathlib
import sys

root, out = map(pathlib.Path, sys.argv[1:])
sys.path.insert(0, str(root / "test"))
from theme_oracle import declarations, parent
out.mkdir(parents=True, exist_ok=True)
source = (root / 'lib/GfxRenderer/GfxRenderer.cpp').read_text()
source = source.replace('#include "../Memory/Memory.h"', '#include <Memory.h>')
# The host-only Rust observer records placements before rasterization.
source = '#ifndef XP_FFI_HOST_FAULT_INJECTION\n#define XP_FFI_HOST_FAULT_INJECTION\n#endif\n' + source
source = source.replace('#include "GfxRenderer.h"', '#include "GfxRenderer.h"\n#include "Trace.h"')
compare = '#if defined(XP_FBF_COMPARE) && XP_FBF_COMPARE\n'
source = compare + '#include "ScreenHeap.h"\n#endif\n' + source
# Observe wrapped layout even if the target answers every query from saved metrics.
core = (root / 'freeink-sdk/libs/ui/FreeInkUI/include/FreeInkUICore.h').read_text()
layout = 'const TextStyle style, Emit &&emit) {'
assert core.count(layout) == 1
core = core.replace(layout, layout + '\n' + compare + '  ::screenHeap::measured("SDK layoutText");\n#endif')
sdk = out / 'freeink-ui'
sdk.mkdir(exist_ok=True)
(sdk / 'FreeInkUICore.h').write_text(compare + '#include "ScreenHeap.h"\n#endif\n' + core)

# Keep the parent types local to the two standalone header fixtures.
header = parent("components/PreparedHeader.h").replace('#include "themes/BaseTheme.h"', declarations())
(out / 'ParentHeader.h').write_text(header)
header_paint = parent("components/PreparedHeader.cpp")
header_paint = header_paint.replace('#include "PreparedHeader.h"', '#include "ParentHeader.h"')
header_paint = header_paint.replace('#include "UIScale.h"', '#include "components/UIScale.h"')
(out / 'ParentHeader.cpp').write_text(header_paint)
anchor = '  fui::header(frame, band, props);'
assert header_paint.count(anchor) == 1
header_paint = header_paint.replace(anchor, '  testWrappedHeader(frame.target());\n' + anchor)
(out / 'PreparedHeader.cpp').write_text(header_paint.replace('namespace fui = freeink::ui;',
    'namespace fui = freeink::ui;\nvoid testWrappedHeader(const fui::DrawTarget& target);'))

# Observe the public metrics at entry so even a cache hit or an empty label counts.
import re
for name in ('getTextWidth', 'getTextHeight', 'getLineHeight', 'getFontAscenderSize', 'getTextAdvanceX',
             'wrappedText', 'truncatedText', 'getCodepointMetrics', 'getSpaceWidth', 'getSpaceAdvance', 'getKerning', 'glyphBaseline', 'resolveTextFontId'):
    pattern = rf'(\bGfxRenderer::{name}\([^{{;]+?\) const \{{)'
    source, occurrences = re.subn(pattern, lambda m: m[0] + '\n' + compare +
                                  f'  screenHeap::measured("{name}");\n#endif\n', source)
    assert occurrences == (2 if name == 'getLineHeight' else 1), name
source, occurrences = re.subn(r'\bxp_native_draw_pixels\(', 'xp_native_draw_pixels_traced(', source)
assert occurrences == 1
matches = re.findall(r'xp_native_draw_pixels_traced\([^;]+?&xp_font_glyph_miss\);', source)
if len(matches) != 1:
    raise SystemExit('Glyph paint observer anchor changed')
anchor = matches[0]
source = source.replace(anchor, anchor[:-2] + ''', [](void* raw, const XpGlyphPlacement* glyph) {
        const auto& c = *static_cast<GlyphContext*>(raw);
        textGoldenGlyph(EpdFontFamily(reinterpret_cast<const EpdFont*>(c.glyphs.slot)), glyph->codepoint, c.paint->x + glyph->x, c.paint->y + glyph->y, c.style);
      });''')
# Drop caps bypass both helper entries; observe their actual API entry too.
anchor = '  if (scale256 <= 0) return 0;'
if source.count(anchor) != 1:
    raise SystemExit('Scaled glyph hook changed: review instrument.py')
source = source.replace(anchor, '  textGoldenScaled(fontId, cp, x, baselineY, style);\n' + anchor)
(out / 'GfxRenderer.cpp').write_text(source)
# Expose only the resolver to the harness, with identical declarations in every TU.
header = (root / 'lib/GfxRenderer/GfxRenderer.h').read_text()
anchor = '  int resolveTextFontId(int fontId, const char* text, EpdFontFamily::Style style) const;'
if header.count(anchor) != 1:
    raise SystemExit('Resolver declaration changed: review instrument.py')
header = header.replace(anchor, ' public:\n' + anchor + '\n private:')
(out / 'GfxRenderer.h').write_text(header)

# These public face queries also work directly through getFontMap().at(id).
source = (root / 'lib/EpdFont/EpdFont.cpp').read_text()
for name in ('getGlyphMetrics', 'getKerning'):
    pattern = rf'(\bEpdFont::{name}\([^{{;]+?\) const \{{)'
    source, occurrences = re.subn(pattern, lambda m: m[0] + '\n' + compare +
                                  f'  screenHeap::measured("{name}");\n#endif\n', source)
    assert occurrences == 1, name
(out / 'EpdFont.cpp').write_text(compare + '#include "ScreenHeap.h"\n#endif\n' + source)

source = (root / "lib/GfxRenderer/RustUiRenderer.cpp").read_text()
anchor = "  return xp_ui_render(&scene, &target, &paint, resources) != 0;"
assert source.count(anchor) == 1
source = source.replace(anchor, """
#ifdef BOOT_OWNER_PIXELS
  if (rejectSplashTarget(target)) return false;
#endif
""" + anchor)
anchor = "#include <Memory.h>"
assert source.count(anchor) == 1
source = source.replace(anchor, anchor + """
#ifdef BOOT_OWNER_PIXELS
#define makeUniqueNoThrow allocateSplash
#define memcmp compareSplash
#endif
""")
(out / "RustUiRenderer.cpp").write_text('#ifdef BOOT_OWNER_PIXELS\n#include "SplashFaults.h"\n#endif\n' + source)

source = (root / "lib/GfxRenderer/PreparedScreenText.cpp").read_text()
for before, after in (
    ("cursor.phase = Phase::Preparing;", "cursor.phase = Phase::Preparing; screenHeap::beginPreparation();"),
    ("  cursor.phase = Phase::Replaying;", "  cursor.phase = Phase::Replaying; screenHeap::beginBand();"),
    ("finishPass() {", "finishPass() { screenHeap::endBand(); screenHeap::endPreparation();"),
    ("owner->preparedText = previous;", "screenHeap::endBand(); screenHeap::endPreparation(); owner->preparedText = previous;"),
):
    assert source.count(before) == 1
    source = source.replace(before, after)
(out / "PreparedScreenText.cpp").write_text('#include "ScreenHeap.h"\n' + source)
