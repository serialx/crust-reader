#include "DefinitionBand.h"

#include <BoardConfig.h>

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3 && !XP_STRIP_RENDER && !defined(XP_APP_TEST)
#include <GfxRenderer.h>
#include <Memory.h>
#include <PreparedScreenText.h>

#include "DefinitionPayload.h"

extern GfxRenderer renderer;

// Rust owns the stack storage for this synchronous decoration traversal.
extern "C" void xp_native_dictionary_record_begin(uintptr_t storage[4], XpUiPlan* plan) {
  static_assert(sizeof(GfxRenderer::RecordScope) <= 4 * sizeof(uintptr_t));
  static_assert(alignof(GfxRenderer::RecordScope) <= alignof(uintptr_t));
  new (storage) GfxRenderer::RecordScope(renderer, *plan);
}
extern "C" void xp_native_dictionary_record_end(void* storage) {
  static_cast<GfxRenderer::RecordScope*>(storage)->~RecordScope();
}
extern "C" XpUiPlan* xp_native_dictionary_recording() { return renderer.currentPlan(); }

extern "C" PreparedScreenText* xp_native_dictionary_labels_prepare() {
  auto labels = makeUniqueNoThrow<PreparedScreenText>(renderer);
  if (labels) labels->beginPreparation();
  return labels.release();
}

extern "C" bool xp_native_dictionary_labels_next(PreparedScreenText* labels) {
  return labels->finishPass() && labels->beginBand();
}

extern "C" bool xp_native_dictionary_labels_finish(PreparedScreenText* labels) {
  const bool complete = labels->finishPass();
  delete labels;
  return complete;
}

// The locked page owns both views. Rust detaches the title for a repeatable copy.
extern "C" bool xp_native_definition_band_begin(const XpDefinitionPayloadStorage* storage, int32_t page,
                                                XpAppText* body, XpAppText* title) {
  const auto& slot = DefinitionPayload::get(storage).slots[0];
  if (page < 0 || page >= slot.totalPages()) return false;
  *body = {};
  if (!slot.pages.empty()) {
    if (!slot.pages[page]) return false;
    const auto bytes = slot.pages[page]->sourceBytes();
    *body = {bytes.data(), bytes.size()};
  }
  *title = {reinterpret_cast<const uint8_t*>(slot.headword.c_str()), strlen(slot.headword.c_str())};
  return true;
}
#endif
