// Lookup application of the C++ reference, for tests/lookup.rs, and the main sequence with a
// hook in place of each lookup, so a test sees every buffer that real text brings to a lookup.

#include <OtLayout.h>
#include <OtShaper.h>

namespace ot {

namespace {

// LookupSettings, as `RawSettings` in tests/lookup.rs.
struct RawSettings {
  Digest digest;
  const uint8_t* subtableDigests;
  uint32_t mask;
  uint8_t hasDigest;
  uint8_t autoZwnj;
  uint8_t autoZwj;
  uint8_t random;
  uint8_t perSyllable;
};

// Called with table -1 in place of propagateAttachmentOffsets().
using Hook = void (*)(void* context, Buffer* buffer, int table, uint32_t lookup, const RawSettings* settings);
thread_local Hook gHook;  // tests run on several threads
thread_local void* gHookContext;

}  // namespace

void applyLookupHooked(const Face&, const Scale&, Buffer& buffer, const int table, const uint32_t lookupIndex,
                       const LookupSettings& s) {
  const RawSettings raw{s.digest,   s.subtableDigests, s.mask,   s.hasDigest,
                        s.autoZwnj, s.autoZwj,         s.random, s.perSyllable};
  gHook(gHookContext, &buffer, table, lookupIndex, &raw);
}
void propagateHooked(Buffer& buffer) { gHook(gHookContext, &buffer, -1, 0, nullptr); }

}  // namespace ot

// A second copy of the main sequence, under other names, that calls the hooks.
#define applyLookup applyLookupHooked
#define propagateAttachmentOffsets propagateHooked
#define insertDottedCircles insertDottedCirclesHooked
#define shape shapeHooked
#define maxRunLength maxRunLengthHooked
#define languageTagsFor languageTagsForHooked
#include <OtShaper.cpp>
#undef applyLookup
#undef propagateAttachmentOffsets
#undef shape

using namespace ot;

extern "C" {

void ot_lookup_apply(const Face* face, const Scale* scale, Buffer* buffer, const int table, const uint32_t lookup,
                     const RawSettings* s) {
  LookupSettings settings;
  settings.hasDigest = s->hasDigest;
  settings.digest = s->digest;
  settings.subtableDigests = s->subtableDigests;
  settings.mask = s->mask;
  settings.autoZwnj = s->autoZwnj;
  settings.autoZwj = s->autoZwj;
  settings.random = s->random;
  settings.perSyllable = s->perSyllable;
  applyLookup(*face, *scale, *buffer, table, lookup, settings);
}
void ot_lookup_propagate(Buffer* buffer) { propagateAttachmentOffsets(*buffer); }
bool ot_lookup_would(const Face* face, const uint32_t lookup, const Digest* digest, const uint32_t* glyphs,
                     const unsigned count, const bool zeroContext) {
  return wouldSubstitute(*face, lookup, *digest, glyphs, count, zeroContext);
}

// A plan as the reader makes it: from the font, else built. nullptr when neither works.
Plan* ot_lookup_plan_new(const Face* face, const uint8_t script, const uint32_t* languages) {
  Plan* plan = new Plan();
  if (plan->load(*face, static_cast<Script>(script), languages) ||
      plan->build(*face, static_cast<Script>(script), languages)) {
    return plan;
  }
  delete plan;
  return nullptr;
}
void ot_lookup_plan_free(Plan* plan) { delete plan; }
bool ot_lookup_plan_would(const Plan* plan, const Face* face, const uint8_t feature, const uint32_t* glyphs,
                          const unsigned count) {
  return plan->wouldSubstitute(*face, static_cast<Plan::WouldFeature>(feature), glyphs, count);
}

// Shapes a text. `hook` has to apply each lookup.
bool ot_lookup_shape(const Face* face, const Scale* scale, const Plan* plan, const uint32_t* text, const unsigned count,
                     Buffer* buffer, const Hook hook, void* context) {
  gHook = hook;
  gHookContext = context;
  return shapeHooked(*face, *scale, *plan, text, count, *buffer, {});
}

}  // extern "C"
