// Compile this probe against the actual profile aggregate on both pointer widths.
#include <BuiltinFontsShared.generated.h>

#include <cstddef>

static_assert(sizeof(EpdGlyph) == 16 && offsetof(EpdGlyph, dataOffset) == 12);
static_assert(sizeof(EpdBuiltinGlyph) == 4);
static_assert(sizeof(EpdBuiltinPlanes) == (sizeof(void*) == 4 ? 20 : 40));
static_assert(sizeof(EpdFontGroup) == 20);
static_assert(sizeof(EpdFontData) == (sizeof(void*) == 4 ? 120 : 216));

extern "C" const EpdFontData* const font_faces[] = {
#include "faces.inc"
};

#include "edges.inc"
extern "C" const EpdFontData* const edge_faces[] = {&edge0, &edge1, &wide0, &wide1};

#ifndef __riscv
extern "C" EpdGlyph native_glyph(const EpdFontData* face, unsigned index) {
  EpdGlyph decoded{};
  return face->glyphAt(index, decoded);
}
#endif
