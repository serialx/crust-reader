// The C++ reference shaper behind C functions, for src/lib.rs: layouts, faces and buffers.

#include <OtShaper.h>

#include <cstddef>

using namespace ot;

namespace {

struct RawTable {
  const uint8_t* data;
  uint32_t length;
};

// Everything in a Buffer but its lists, as `State` in src/lib.rs.
struct State {
  uint32_t idx;
  uint32_t maxLength;
  int32_t maxOps;
  uint32_t randomState;
  Digest digest;
  uint8_t successful;
  uint8_t nestedTooDeep;
  uint8_t serial;
  uint8_t partialContext;
  uint8_t hasDefaultIgnorables;
  uint8_t hasBrokenSyllable;
  uint8_t hasGposAttachment;
};

struct Lists {
  const GlyphInfo* info;
  size_t infoCount;
  const GlyphPosition* pos;
  size_t posCount;
};

}  // namespace

extern "C" {

// Sizes and offsets of the types that both languages lay out the same.
size_t ot_layouts(uint32_t* out) {
  const uint32_t values[] = {
      sizeof(GlyphInfo),
      offsetof(GlyphInfo, codepoint),
      offsetof(GlyphInfo, mask),
      offsetof(GlyphInfo, glyphIndex),
      offsetof(GlyphInfo, glyphProps),
      offsetof(GlyphInfo, unicodeProps),
      offsetof(GlyphInfo, ligProps),
      offsetof(GlyphInfo, syllable),
      offsetof(GlyphInfo, category),
      offsetof(GlyphInfo, position),
      sizeof(GlyphPosition),
      offsetof(GlyphPosition, xAdvance),
      offsetof(GlyphPosition, yAdvance),
      offsetof(GlyphPosition, xOffset),
      offsetof(GlyphPosition, yOffset),
      offsetof(GlyphPosition, attachChain),
      offsetof(GlyphPosition, attachType),
      sizeof(Digest),
      sizeof(Scale),
      offsetof(Scale, xMult),
      offsetof(Scale, yMult),
      offsetof(Scale, xMultf),
      offsetof(Scale, yMultf),
      offsetof(Scale, xPpem),
      offsetof(Scale, yPpem),
      MAX_NESTING_LEVEL,
      MAX_CONTEXT_LENGTH,
  };
  const size_t count = sizeof(values) / sizeof(values[0]);
  for (size_t i = 0; i < count; i++) out[i] = values[i];
  return count;
}

void ot_set_heap_check(const HeapCheck check) { setHeapCheck(check); }

// The face reads the font in place. nullptr when it cannot be used.
Face* ot_face_new(const uint8_t* font, const uint32_t length) {
  FaceTables tables;
  if (!tablesFromSfnt(font, length, &tables)) return nullptr;
  Face* face = new Face();
  if (face->init(tables)) return face;
  delete face;
  return nullptr;
}
void ot_face_free(Face* face) { delete face; }

Buffer* ot_buffer_new() { return new Buffer(); }
void ot_buffer_free(Buffer* buffer) { delete buffer; }
void ot_buffer_set(Buffer* buffer, const State* s, const Lists* lists) {
  buffer->prepare(s->maxLength);
  buffer->info.assign(lists->info, lists->info + lists->infoCount);
  buffer->pos.assign(lists->pos, lists->pos + lists->posCount);
  buffer->idx = s->idx;
  buffer->maxOps = s->maxOps;
  buffer->randomState = s->randomState;
  buffer->digest = s->digest;
  buffer->successful = s->successful;
  buffer->nestedTooDeep = s->nestedTooDeep;
  buffer->serial = s->serial;
  buffer->partialContext = s->partialContext;
  buffer->hasDefaultIgnorables = s->hasDefaultIgnorables;
  buffer->hasBrokenSyllable = s->hasBrokenSyllable;
  buffer->hasGposAttachment = s->hasGposAttachment;
}
void ot_buffer_get(const Buffer* buffer, State* s, Lists* lists) {
  *s = State{buffer->idx,
             buffer->maxLength,
             buffer->maxOps,
             buffer->randomState,
             buffer->digest,
             buffer->successful,
             buffer->nestedTooDeep,
             buffer->serial,
             buffer->partialContext,
             buffer->hasDefaultIgnorables,
             buffer->hasBrokenSyllable,
             buffer->hasGposAttachment};
  *lists = Lists{buffer->info.data(), buffer->info.size(), buffer->pos.data(), buffer->pos.size()};
}

// Buffer operations and digests, for tests/buffer.rs.
bool ot_buffer_prepare(Buffer* b, const unsigned maxGlyphs) { return b->prepare(maxGlyphs); }
uint8_t ot_buffer_allocate_lig_id(Buffer* b) { return b->allocateLigId(); }
bool ot_buffer_can_grow(Buffer* b, const unsigned extra) { return b->canGrow(extra); }
void ot_buffer_remove_glyph(Buffer* b, const unsigned i) { b->removeGlyph(i); }
void ot_buffer_move_glyph(Buffer* b, const unsigned from, const unsigned to) { b->moveGlyph(from, to); }
void ot_buffer_reverse_range(Buffer* b, const unsigned start, const unsigned end) { b->reverseRange(start, end); }
void ot_buffer_refresh_digest(Buffer* b) { b->refreshDigest(); }
void ot_digest_add(Digest* d, const uint32_t glyph) { d->add(glyph); }
void ot_digest_add_range(Digest* d, const uint32_t a, const uint32_t b) { d->addRange(a, b); }
bool ot_digest_may_have(const Digest* d, const uint32_t glyph) { return d->mayHave(glyph); }
bool ot_digest_may_intersect(const Digest* a, const Digest* b) { return a->mayIntersect(*b); }
bool ot_digest_record_may_have(const uint8_t* record, const uint32_t glyph) {
  return digestRecordMayHave(record, glyph);
}

// GlyphInfo's derived values, in the order of `derived` in tests/buffer.rs.
size_t ot_glyph_info_values(const GlyphInfo* g, uint32_t* out) {
  const uint32_t values[] = {
      g->genCat(),          g->isUnicodeMark(), g->combiningClass(), g->isDefaultIgnorable(),
      g->isZwnj(),          g->isZwj(),         g->isHidden(),       g->syllableType(),
      g->isBaseGlyph(),     g->isLigature(),    g->isMark(),         g->substituted(),
      g->ligated(),         g->multiplied(),    g->ligId(),          g->ligatedAndDidntMultiply(),
      g->ligatedInternal(), g->ligComp(),       g->ligNumComps(),    g->ligNumCompsInLigation()};
  const size_t count = sizeof(values) / sizeof(values[0]);
  for (size_t i = 0; i < count; i++) out[i] = values[i];
  return count;
}
void ot_glyph_info_set_lig(GlyphInfo* g, const bool ligature, const unsigned id, const unsigned n) {
  ligature ? g->setLigPropsForLigature(id, n) : g->setLigPropsForMark(id, n);
}
uint8_t ot_pack_syllable(const unsigned serial, const unsigned type) { return GlyphInfo::packSyllable(serial, type); }

// Table reads, for tests/table.rs. Every reader at `offset`.
void ot_table_reads(const uint8_t* data, const uint32_t length, const uint32_t offset, uint32_t* out,
                    RawTable* tables) {
  const Table t(data, length);
  out[0] = t.u8(offset);
  out[1] = t.u16(offset);
  out[2] = static_cast<uint32_t>(t.s16(offset));
  out[3] = t.u24(offset);
  out[4] = t.u32(offset);
  out[5] = t.has(offset, 3);
  out[6] = t.count16(offset, offset + 2, 6);
  const Table views[] = {t.at(offset), t.offset16(offset), t.offset32(offset)};
  for (int i = 0; i < 3; i++) tables[i] = RawTable{views[i].data(), views[i].length()};
}
int ot_coverage_index(const uint8_t* data, const uint32_t length, const uint32_t glyph) {
  return coverageIndex(Table(data, length), glyph);
}
uint16_t ot_class_of(const uint8_t* data, const uint32_t length, const uint32_t glyph) {
  return classOf(Table(data, length), glyph);
}

}  // extern "C"
