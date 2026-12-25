// Faces, language systems, filters and plans of the C++ reference, for tests/face.rs and tests/plan.rs.

#include <cstring>

// The filters and the "would substitute" ranges of a plan are private. This file only reads them.
#include <OtFace.h>
#include <OtLayout.h>
#include <OtLayoutInternal.h>
#include <OtUnicodeData.h>

#include <vector>
#define private public
#include <OtPlan.h>
#undef private

using namespace ot;

namespace {

struct RawTable {
  const uint8_t* data;
  uint32_t length;
};
RawTable raw(const Table& t) { return {t.data(), t.length()}; }

// `FaceValues` in tests/face.rs.
struct FaceValues {
  RawTable layout[2];
  RawTable compiledPlans;
  uint32_t glyphCount;
  uint16_t upem;
  uint16_t lookupCount[2];
  uint8_t hasGlyphClasses;
  uint8_t hasFilters[2];
};

// `PlanValues` in tests/plan.rs.
struct PlanValues {
  uint32_t chosenScript;
  uint32_t globalMask;
  uint32_t indicMasks[Plan::INDIC_MASK_COUNT];
  uint32_t useRphfMask;
  uint32_t useTopographicalMasks[4];
  uint16_t would[Plan::WS_COUNT][2];
  uint8_t wouldStage[Plan::WS_COUNT];
  uint8_t script;
  uint8_t shaper;
  int8_t indicConfig;  // index, or -1
  uint8_t applyGpos;
  uint8_t fallbackGlyphClasses;
  uint8_t zeroMarks;
  uint8_t adjustMarkPositioningWhenZeroing;
  uint8_t isOldSpec;
  uint8_t zeroContext;
};
struct PlanLists {
  const PlannedLookup* lookups;
  size_t lookupCount;
  const Stage* stages;
  size_t stageCount;
};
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

void ot_face_values(const Face* f, FaceValues* out) {
  *out = FaceValues{{raw(f->layout(GSUB)), raw(f->layout(GPOS))},
                    raw(f->compiledPlans()),
                    f->glyphCount(),
                    f->upem(),
                    {f->lookupCount(GSUB), f->lookupCount(GPOS)},
                    f->hasGlyphClasses(),
                    {f->filters(GSUB) != nullptr, f->filters(GPOS) != nullptr}};
}
bool ot_face_nominal_glyph(const Face* f, const uint32_t cp, uint32_t* glyph) { return f->nominalGlyph(cp, glyph); }
int32_t ot_face_advance(const Face* f, const uint32_t glyph) { return f->advance(glyph); }
uint16_t ot_face_glyph_props(const Face* f, const uint32_t glyph) { return f->glyphProps(glyph); }
bool ot_face_mark_set_covers(const Face* f, const uint32_t set, const uint32_t glyph) {
  return f->markSetCovers(set, glyph);
}
uint32_t ot_face_sanitize_lookup_props(const Face* f, const uint32_t props) { return f->sanitizeLookupProps(props); }
void ot_face_lookup(const Face* f, const int table, const uint32_t index, RawTable* lookup, uint32_t* props,
                    uint16_t* subtables) {
  const Table t = f->lookup(table, index);
  *lookup = raw(t);
  *props = f->lookupProps(t);
  *subtables = Face::subtableCount(t);
}
void ot_scale_new(const int32_t scale, const unsigned ppem, const uint16_t upem, Scale* out) {
  *out = Scale{};
  out->set(scale, ppem, upem);
}
int32_t ot_scale_em(const Scale* s, const int32_t v, float* fscale) {
  *fscale = s->emFscaleX(v);
  return s->emScaleX(v);
}
void ot_resolve_extension(const int table, uint16_t* type, RawTable* t) {
  Table st(t->data, t->length);
  layout::resolveExtension(table, *type, st);
  *t = raw(st);
}
void ot_lookup_digest(const Face* f, const int table, const uint32_t index, Digest* out) {
  *out = lookupDigest(*f, table, index);
}
// Writes at most `room` bytes and returns how many there are.
size_t ot_subtable_digests(const Face* f, const int table, const uint32_t index, uint8_t* out, const size_t room) {
  std::vector<uint8_t> digests;
  appendSubtableDigests(*f, table, index, digests);
  if (!digests.empty() && digests.size() <= room) std::memcpy(out, digests.data(), digests.size());
  return digests.size();
}

void ot_select_language_system(const Face* f, const int table, const uint8_t script, const uint32_t* languages,
                               uint32_t* chosen, uint32_t* key, RawTable* langSys) {
  const LanguageSystem ls = selectLanguageSystem(f->layout(table), static_cast<Script>(script), languages);
  *chosen = ls.chosenScript;
  *key = ls.key;
  *langSys = raw(ls.langSys);
}
Plan* ot_plan_new() { return new Plan(); }
void ot_plan_free(Plan* p) { delete p; }
bool ot_plan_build(Plan* p, const Face* f, const uint8_t script, const uint32_t* languages) {
  return p->build(*f, static_cast<Script>(script), languages);
}
bool ot_plan_load(Plan* p, const Face* f, const uint8_t script, const uint32_t* languages) {
  return p->load(*f, static_cast<Script>(script), languages);
}
void ot_plan_values(const Plan* p, PlanValues* out) {
  *out = PlanValues{};
  out->chosenScript = p->chosenScript;
  out->globalMask = p->globalMask;
  std::memcpy(out->indicMasks, p->indicMasks, sizeof(out->indicMasks));
  out->useRphfMask = p->useRphfMask;
  std::memcpy(out->useTopographicalMasks, p->useTopographicalMasks, sizeof(out->useTopographicalMasks));
  for (int i = 0; i < Plan::WS_COUNT; i++) {
    out->would[i][0] = p->would_[i].start;
    out->would[i][1] = p->would_[i].end;
  }
  std::memcpy(out->wouldStage, p->wouldStage, sizeof(out->wouldStage));
  out->script = static_cast<uint8_t>(p->script);
  out->shaper = static_cast<uint8_t>(p->shaper);
  out->indicConfig = static_cast<int8_t>(p->indicConfig ? p->indicConfig - INDIC_CONFIGS : -1);
  out->applyGpos = p->applyGpos;
  out->fallbackGlyphClasses = p->fallbackGlyphClasses;
  out->zeroMarks = p->zeroMarks;
  out->adjustMarkPositioningWhenZeroing = p->adjustMarkPositioningWhenZeroing;
  out->isOldSpec = p->isOldSpec;
  out->zeroContext = p->zeroContext_;
}
void ot_plan_lists(const Plan* p, const int table, PlanLists* out) {
  *out =
      PlanLists{p->lookups[table].data(), p->lookups[table].size(), p->stages[table].data(), p->stages[table].size()};
}
void ot_plan_settings(const Plan* p, const int table, const size_t i, Settings* out) {
  const LookupSettings s = p->settings(table, i);
  *out = Settings{s.digest, s.subtableDigests, s.mask, s.hasDigest, s.autoZwnj, s.autoZwj, s.random, s.perSyllable};
}
// Without the size of the class itself, which the languages do not share.
size_t ot_plan_heap_bytes(const Plan* p) { return p->memoryBytes() - sizeof(Plan); }
// Language tags of table entry `i`, zero-terminated; nullptr past the end.
const uint32_t* ot_language_tags(const size_t i) {
  return i < sizeof(ucd::LANGUAGES) / sizeof(ucd::LANGUAGES[0]) ? ucd::LANGUAGES[i].tags : nullptr;
}
size_t ot_indic_configs(uint32_t* out) {
  size_t n = 0;
  for (const IndicConfig& c : INDIC_CONFIGS) {
    out[n++] = c.virama;
    out[n++] = c.rephPos;
    out[n++] = c.rephMode;
    out[n++] = c.blwfMode;
  }
  return n;
}

}  // extern "C"
