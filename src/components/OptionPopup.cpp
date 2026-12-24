#include "OptionPopup.h"

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <Memory.h>

#include <cstring>

#include "fontIds.h"

extern MappedInputManager mappedInputManager;

static void paintOptionHints(GfxRenderer& renderer) {
  const auto labels = mappedInputManager.mapLabels(tr(STR_BACK), tr(STR_SELECT), tr(STR_DIR_UP), tr(STR_DIR_DOWN));
  GUI.drawButtonHints(renderer, labels.btn1, labels.btn2, labels.btn3, labels.btn4);
}

void OptionPopup::paintFrozen(GfxRenderer& renderer, int selection) const {
  paintOptionHints(renderer);
  paintDialog<true>(renderer, selection);
}

std::unique_ptr<SavedOptionDialog> SavedOptionDialog::capture(const OptionPopup& popup) {
  auto copy = makeUniqueNoThrow<SavedOptionDialog>();
  if (!copy) return {};
  copy->count = popup.optionCount();
  copy->firstOption = popup.firstOption;
  const size_t rows = std::min<size_t>(copy->count - copy->firstOption, OptionPopup::MAX_OPTIONS);
  copy->texts[0] = popup.caption();
  copy->texts[1] = popup.subject();
  copy->texts[2] = popup.body();
  for (unsigned i = 0; i < rows; ++i) copy->texts[3 + i] = popup.optionLabel(copy->firstOption + i);
  size_t bytes = 0;
  for (const auto* s : copy->texts)
    if (s) bytes += strlen(s) + 1;
  copy->storage = makeUniqueNoThrow<char[]>(bytes);
  if (!copy->storage) return {};
  char* at = copy->storage.get();
  for (auto& s : copy->texts) {
    if (!s) continue;
    const size_t n = strlen(s) + 1;
    memcpy(at, s, n);
    s = at;
    at += n;
  }
  return copy;
}

void SavedOptionDialog::paint(GfxRenderer& renderer, int selection, bool hints) const {
  if (hints) paintOptionHints(renderer);
  freeink::ui::InteractionBuffer<1> hits;
  OptionPopup::paintContent<true>(renderer, selection, *this, hits, nullptr);
}

// Rust paints a copy itself (app/epub/option_popup/saved.rs).
static_assert(sizeof(SavedOptionDialog) == 88 && alignof(SavedOptionDialog) == 4);
#endif
