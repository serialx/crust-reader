// The phases of the C++ shaping sequence, for tests/shaper.rs, and the C++ lookups, which the
// tests let the Rust sequence run on.

#include <OtShaper.h>
#include <OtShaperInternal.h>
#include <OtUnicodeData.h>

#include <algorithm>
#include <cstring>
#include <string>

// The display reordering, with what it needs of Utf8.cpp.
#include "../../../lib/Utf8/IndicReorder.cpp"

// xp_core::utf8::next on a NUL-terminated text: NUL gives 0 and does not advance.
uint32_t utf8NextCodepoint(const unsigned char** string) {
  const unsigned char* p = *string;
  const unsigned lead = p[0];
  if (lead < 0x80) {
    *string += lead != 0;
    return lead;
  }
  const int count = lead >= 0xF8 ? 1 : lead >= 0xF0 ? 4 : lead >= 0xE0 ? 3 : lead >= 0xC0 ? 2 : 1;
  if (count == 1) {
    *string += 1;
    return 0xFFFD;
  }
  uint32_t cp = lead & ((1u << (7 - count)) - 1);
  for (int i = 1; i < count; i++) {
    if ((p[i] & 0xC0) != 0x80) {
      *string += i;
      return 0xFFFD;
    }
    cp = (cp << 6) | (p[i] & 0x3F);
  }
  constexpr uint32_t MINIMUM[] = {0, 0, 0x80, 0x800, 0x10000};
  const bool valid = cp >= MINIMUM[count] && !(cp >= 0xD800 && cp <= 0xDFFF) && cp <= 0x10FFFF;
  *string += valid ? count : 1;
  return valid ? cp : 0xFFFD;
}

// What xp_core::utf8::encode writes. Only characters of three bytes and tokens come here.
void utf8AppendCodepoint(const uint32_t cp, std::string& out) {
  if (cp < 0x10000) {
    out += static_cast<char>(0xE0 | (cp >> 12));
  } else {
    out += static_cast<char>(0xF0 | (cp >> 18));
    out += static_cast<char>(0x80 | ((cp >> 12) & 0x3F));
  }
  out += static_cast<char>(0x80 | ((cp >> 6) & 0x3F));
  out += static_cast<char>(0x80 | (cp & 0x3F));
}

using namespace ot;

namespace {

struct Bytes {
  const void* data;
  size_t size;
};
template <typename T, size_t N>
Bytes bytes(const T (&array)[N]) {
  return {array, sizeof(array)};
}

// `RawSettings` in tests/common/mod.rs.
struct Settings {
  Digest digest;
  const uint8_t* subtableDigests;
  uint32_t mask;
  uint8_t hasDigest;
  uint8_t autoZwnj;
  uint8_t autoZwj;
  uint8_t random;
  uint8_t perSyllable;
};

}  // namespace

extern "C" {

// The generated tables, in the order of `tables_are_the_same_bytes`. False past the last.
bool shaper_table(const size_t i, Bytes* out) {
  const Bytes tables[] = {
      bytes(ucd::PROPS),
      bytes(ucd::PROPS_INDEX),
      bytes(ucd::DECOMPOSITIONS),
      bytes(ucd::COMPOSITIONS),
      bytes(ucd::LANGUAGES),
      bytes(machines::INDIC_CLASSES),
      bytes(machines::USE_CLASSES),
      bytes(machines::INDIC_TRANSITIONS),
      bytes(machines::USE_TRANSITIONS),
      bytes(machines::INDIC_ACCEPT),
      bytes(machines::USE_ACCEPT),
  };
  if (i >= sizeof(tables) / sizeof(tables[0])) return false;
  *out = tables[i];
  return true;
}

void shaper_char_data(const uint32_t cp, CharData* out) { *out = charData(cp); }
void shaper_set_unicode_props(GlyphInfo* info, Buffer* buffer) { setUnicodeProps(*info, *buffer); }
const uint32_t* shaper_language_tags(const char* bcp47) { return languageTagsFor(bcp47); }
unsigned shaper_max_run_length(const Buffer* buffer) { return maxRunLength(*buffer); }

void shaper_vowel_constraints(const uint8_t script, Buffer* buffer) {
  preprocessVowelConstraints(static_cast<Script>(script), *buffer);
}
void shaper_normalize(const Face* face, const Plan* plan, Buffer* buffer) { normalize(*face, *plan, *buffer); }
void shaper_setup_masks(const uint8_t shaper, Buffer* buffer) {
  if (static_cast<ShaperKind>(shaper) == ShaperKind::Indic) indicSetupMasks(*buffer);
  if (static_cast<ShaperKind>(shaper) == ShaperKind::Use) useSetupMasks(*buffer);
}
void shaper_run_pause(const uint8_t pause, const Face* face, const Plan* plan, Buffer* buffer) {
  switch (static_cast<Pause>(pause)) {
    case Pause::None:
      break;
    case Pause::IndicSetupSyllables:
      return indicSetupSyllables(*buffer);
    case Pause::IndicInitialReordering:
      return indicInitialReordering(*face, *plan, *buffer);
    case Pause::IndicFinalReordering:
      return indicFinalReordering(*face, *plan, *buffer);
    case Pause::UseSetupSyllables:
      return useSetupSyllables(*plan, *buffer);
    case Pause::UseClearSubstitutionFlags:
      for (GlyphInfo& g : buffer->info) g.glyphProps &= ~props::SUBSTITUTED;
      break;
    case Pause::UseRecordRphf:
      return useRecordRphf(*plan, *buffer);
    case Pause::UseRecordPref:
      return useRecordPref(*buffer);
    case Pause::UseReorder:
      return useReorder(*face, *buffer);
  }
}

bool shaper_shape(const Face* face, const Scale* scale, const Plan* plan, const uint32_t* codepoints,
                  const unsigned count, Buffer* buffer, const unsigned before, const unsigned after,
                  const bool partial) {
  return shape(*face, *scale, *plan, codepoints, count, *buffer, RunContext{before, after, partial});
}

// The part of shape() before the first lookup, for examples/shaper_speed.rs.
void shaper_before_lookups(const Face* face, const Plan* plan, const uint32_t* codepoints, const unsigned count,
                           Buffer* buffer) {
  buffer->prepare(count * 2 + 16);
  for (unsigned i = 0; i < count; i++) {
    GlyphInfo g{};
    g.codepoint = codepoints[i];
    g.mask = plan->globalMask;
    setUnicodeProps(g, *buffer);
    if (g.isZwj()) g.unicodeProps |= uprops::CONTINUATION;
    buffer->info.push_back(g);
  }
  if (plan->shaper != ShaperKind::Default) preprocessVowelConstraints(plan->script, *buffer);
  normalize(*face, *plan, *buffer);
  shaper_setup_masks(static_cast<uint8_t>(plan->shaper), buffer);
  for (GlyphInfo& g : buffer->info) {
    g.codepoint = g.glyphIndex;
    g.glyphProps = face->glyphProps(g.codepoint);
    g.ligProps = 0;
  }
  buffer->refreshDigest();
}

void shaper_apply_lookup(const Face* face, const Scale* scale, Buffer* buffer, const int table, const uint32_t index,
                         const Settings* s) {
  LookupSettings settings;
  settings.hasDigest = s->hasDigest;
  settings.digest = s->digest;
  settings.subtableDigests = s->subtableDigests;
  settings.mask = s->mask;
  settings.autoZwnj = s->autoZwnj;
  settings.autoZwj = s->autoZwj;
  settings.random = s->random;
  settings.perSyllable = s->perSyllable;
  applyLookup(*face, *scale, *buffer, table, index, settings);
}
bool shaper_would_substitute(const Face* face, const uint32_t index, const Digest* digest, const uint32_t* glyphs,
                             const unsigned count, const bool zeroContext) {
  return wouldSubstitute(*face, index, *digest, glyphs, count, zeroContext);
}
void shaper_propagate_attachment_offsets(Buffer* buffer) { propagateAttachmentOffsets(*buffer); }

// Display reordering. The result is valid until the thread's next call; nullptr: unchanged.
const char* shaper_reorder_for_display(const char* text, size_t* length) {
  thread_local std::string out;
  if (!indicReorderForDisplay(text, out)) return nullptr;
  *length = out.size();
  return out.data();
}

}  // extern "C"
