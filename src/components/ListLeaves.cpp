// The leaves of a Rust list that need the native renderer or the theme. The Rust side is
// app/scene/list/leaves.rs. The caller holds the render lock and keeps all operands alive.
#include "ListBandPresentation.h"

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <FreeInkUIIcon.h>
#include <HalClock.h>
#include <HalGPIO.h>
#include <HalPowerManager.h>
#include <Memory.h>

#include "CrossPointSettings.h"
#include "MappedInputManager.h"
#include "PreparedHeader.h"
#include "UITheme.h"
#include "icons/search32.h"

extern GfxRenderer renderer;
extern MappedInputManager mappedInputManager;

namespace {
struct ListScope {
  GfxRenderer::RecordScope record;
  std::array<int, 4> clip;
};
static_assert(sizeof(ListScope) <= 8 * sizeof(uintptr_t) && alignof(ListScope) <= alignof(uintptr_t));

struct ListHeader {
  enum Flag : uint8_t { Back = 1, ThemeRect = 2, Search = 4, Sample = 8 };
  const char* title;     // Null draws no title.
  const char* trailing;  // Null draws no label.
  XpUiCommand* cut;      // The saved cut of the title, or null.
  HeaderSample* sample;  // Flag::Sample fills it before the header reads it.
  XpUiRect rect;
  XpUiRect clip;
  uint8_t flags;
};
static_assert(sizeof(void*) != 4 || sizeof(ListHeader) == 36);

// Both build full style tables. Return before the header measures or draws text.
[[gnu::noinline]] std::unique_ptr<PreparedHeader> makeHeader() { return makeUniqueNoThrow<PreparedHeader>(); }
[[gnu::noinline]] void setSearchIcon(PreparedHeader& header) {
  header.setTrailingIcon(freeink::ui::bitmapFromIcon(icon_search_32));
}
}  // namespace

// Sample the battery and the clock of a header.
extern "C" void xp_native_list_status(HeaderSample* out) {
  auto& sample = *out;
  sample = {};
  sample.percentage = powerManager.getBatteryPercentage();
  sample.charging = gpio.isUsbConnected();
  if (SETTINGS.clockShowInHeader && halClock.isAvailable())
    halClock.formatTime(sample.clock, sizeof(sample.clock), SETTINGS.clockFormat == 1);
}

// Renderer calls go into `plan`, inside `clip` if there is one, until the end of the scope.
extern "C" void xp_native_list_scope_begin(uintptr_t storage[8], XpUiPlan* plan, const XpUiRect* clip) {
  new (storage) ListScope{{renderer, *plan}, renderer.getClipRect()};
  if (clip) renderer.setClipRect(clip->x, clip->y, clip->w, clip->h);
}

extern "C" void xp_native_list_scope_end(void* storage) {
  auto& scope = *static_cast<ListScope*>(storage);
  renderer.setClipRect(scope.clip[0], scope.clip[1], scope.clip[2], scope.clip[3]);
  scope.~ListScope();
}

// Called inside a scope without a clip, because the header measures before it is clipped.
extern "C" bool xp_native_list_header(const ListHeader* request) {
  const auto& r = *request;
  if (!r.title && GUI.homeThemeKind() == 3) return true;
  auto header = makeHeader();
  if (!header) return false;
  if (r.flags & ListHeader::Sample) xp_native_list_status(r.sample);
  const Rect rect = r.flags & ListHeader::ThemeRect ? UITheme::getInstance().getHeaderRect(renderer, true, false)
                                                    : Rect{r.rect.x, r.rect.y, r.rect.w, r.rect.h};
  header->capture(renderer, rect, r.title, r.trailing, r.flags & ListHeader::Back, r.sample);
  if (r.flags & ListHeader::Search) setSearchIcon(*header);
  const auto previous = renderer.getClipRect();
  renderer.setClipRect(r.clip.x, r.clip.y, r.clip.w, r.clip.h);
  header->paint(renderer, r.title ? r.cut : nullptr);
  renderer.setClipRect(previous[0], previous[1], previous[2], previous[3]);
  return true;
}

// A sub-header with an optional label at its right side, or a line of help text.
// Called inside a scope with the clip of the scene.
extern "C" void xp_native_list_caption(const XpUiRect* r, const char* label, const char* trailing, bool help) {
  const Rect rect{r->x, r->y, r->w, r->h};
  if (help)
    GUI.drawHelpText(renderer, rect, label);
  else
    GUI.drawSubHeader(renderer, rect, label, trailing);
}

// Put back, confirm, previous and next into the order of the buttons.
extern "C" void xp_native_list_map_labels(const char* labels[4]) {
  const auto mapped = mappedInputManager.mapLabels(labels[0], labels[1], labels[2], labels[3]);
  labels[0] = mapped.btn1;
  labels[1] = mapped.btn2;
  labels[2] = mapped.btn3;
  labels[3] = mapped.btn4;
}
#endif
