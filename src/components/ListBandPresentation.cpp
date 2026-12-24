#include "ListBandPresentation.h"

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <Logging.h>
#include <Memory.h>
#include <esp_memory_utils.h>

#include <algorithm>
#include <utility>

#include "UITheme.h"
#include "UiPlanMetrics.h"
#include "fontIds.h"

extern HalDisplay display;

namespace {
constexpr int bandRows = residentpanel::bandRows;
constexpr size_t planBudget = 24 * 1024;
// The heap header and the nontrivial array destructor count precede the elements.
constexpr size_t planArrayOverhead = 8 + sizeof(size_t);

struct RustRecording {  // Recording in app/scene/overlay.rs
  const ListBandPresentation::Popup* entry;
  size_t budget;
  uint32_t* generation;
  bool list;
};
static_assert(sizeof(void*) != 4 || (sizeof(RustRecording) == 16 && sizeof(ListBandPresentation::Popup) == 8));
extern "C" XpUiPlan* xp_popup_record(const RustRecording* request);
}  // namespace

ListBandPresentation::ListBandPresentation(GfxRenderer& renderer, const XpUiScene& scene)
    : renderer(renderer), scene(scene) {}

ListBandPresentation::~ListBandPresentation() {
  if (installed) display.setResidentTextSource(nullptr);
  if (releaseRaster) releaseRaster(rasterOwner);
}

bool ListBandPresentation::stamp(Paint paint, void* owner, const XpUiCommand& command, XpUiRect clip) {
  const auto previous = renderer.getClipRect();
  renderer.setClipRect(clip.x, clip.y, clip.w, clip.h);
  paint(owner, &target, &command, clip);
  renderer.setClipRect(previous[0], previous[1], previous[2], previous[3]);
  return xp_ui_plan_ready(listPlan.get());
}

bool ListBandPresentation::text(const XpUiCommand& command, XpUiRect clip, const char* value) {
  if (!value) return false;
  renderer.drawUiText(command, clip, value);
  return xp_ui_plan_ready(listPlan.get());
}

struct ListBandPresentation::Frozen {
  XpGlyphTarget target{};
  std::unique_ptr<uint8_t[]> scratch;
  OwnedPlan listPlan;
  std::unique_ptr<OwnedPlan[]> popupPlans;
  unsigned popupCount = 0;
  uint16_t planBytes = 0;
  static const uint8_t* band(void* raw, int first, int rows) {
    auto& frame = *static_cast<Frozen*>(raw);
    auto t = frame.target;
    t.buffer = frame.scratch.get();
    t.bufferLen = rows * residentpanel::stride();
    t.originY = first;
    t.rows = rows;
    t.strip = 1;
    if (!xp_ui_plan_replay(frame.listPlan.get(), &t)) return nullptr;
    for (unsigned i = 0; i < frame.popupCount; ++i)
      if (!xp_ui_plan_replay(frame.popupPlans[i].get(), &t)) return nullptr;
    return t.buffer;
  }
};

// Only a recorded scene can outlive the frame. An image or a white page has no list plan.
bool ListBandPresentation::releaseDetachedRows(DetachedRows& out) {
  if (!complete || !listPlan || !scratch) return false;
  auto frozen = makeUniqueNoThrow<Frozen>();
  if (!frozen) return false;
  frozen->popupCount = popupCount;
  frozen->planBytes = planBytes();
  frozen->listPlan = std::move(listPlan);
  frozen->popupPlans = std::move(popupPlans);
  frozen->target = target;
  frozen->target.buffer = nullptr;
  frozen->scratch = std::move(scratch);
  static constexpr DetachedRows::Operations ops{Frozen::band,
                                                [](void* p) { delete static_cast<Frozen*>(p); },
                                                nullptr,
                                                nullptr,
                                                [](void* p) { return static_cast<Frozen*>(p)->scratch.get(); },
                                                [](void* p) -> size_t { return static_cast<Frozen*>(p)->planBytes; },
                                                true};
  out.adopt(frozen.release(), ops);
  return true;
}

bool ListBandPresentation::popup(void* owner, const PopupRequest& request) {
  auto& frame = *static_cast<ListBandPresentation*>(owner);
  return frame.shown && frame.submitPopup(request);
}

bool ListBandPresentation::deliver(std::unique_ptr<ListBandPresentation> frame, PresentationSource::Use use,
                                   void* context, DetachedRows* serial) {
  if (frame->shown) {
    // A popup request may replace the saved popup. Restore it only when rows are read.
    if (serial && !frame->restorePopups()) return false;
    frame->popupsDeferred = !serial;
  }
  if (serial) return frame->releaseDetachedRows(*serial);
  PresentationRows rows{frame.get(), [](void* owner, uint8_t* dst, int first, int count) {
                          auto& frame = *static_cast<ListBandPresentation*>(owner);
                          if (frame.popupsDeferred && !frame.restorePopups()) return false;
                          return frame.paintRows(dst, first, count);
                        }};
  rows.popup = popup;
  use(context, rows);
  return true;
}

bool ListBandPresentation::prepare(const XpUiPaint& bindings, Freeze capture) {
  if (!collect(bindings)) return false;
  if (recordList(capture, bindings.context)) {
    resources = {};
    return true;
  }
  LOG_ERR("FBF", "Cannot record list");
  complete = false;
  return false;
}

bool ListBandPresentation::collect(const XpUiPaint& bindings) {
  wireInverted = display.isInverted();
  if (!scene.commands || !display.usesBandPath() || scene.command_count == 0 || scene.commands[0].kind != XP_UI_CLEAR)
    return false;
  XpPageTarget page{};
  renderer.pageTarget(page);
  target = page.glyphs;
  if (target.width != residentpanel::width() || target.height != residentpanel::height() ||
      target.stride != residentpanel::stride() || target.strip || target.scanning || target.plane != GfxRenderer::BW)
    return false;
  scratch = makeUniqueNoThrow<uint8_t[]>(residentpanel::bandBytes());
  resources = bindings;
  complete = scratch != nullptr;
  return complete;
}

bool ListBandPresentation::recordList(Freeze freeze, void* owner) {
  const auto* fonts = renderer.getFontMap().raw();
  UiPlanMetrics metrics(fonts);
  struct Resources {
    ListBandPresentation& frame;
    Freeze freeze;
    void* owner;
  } context{*this, freeze, owner};
  const XpUiRecorder bindings{
      &context,
      [](void* raw, uint32_t handle, uint32_t generation) {
        const auto& source = static_cast<Resources*>(raw)->frame.resources;
        return source.resource_valid && source.resource_valid(source.context, handle, generation);
      },
      [](void* raw, XpUiPlan*, const XpUiCommand* command, XpUiRect clip, const uint8_t* text, size_t) {
        auto& c = *static_cast<Resources*>(raw);
        if (command->kind == XP_UI_TEXT) return c.frame.text(*command, clip, reinterpret_cast<const char*>(text));
        return c.freeze(c.owner, c.frame, *command, clip);
      },
      nullptr};
  for (unsigned pass = 0; pass < 2; ++pass) {
    listPlan.reset(xp_ui_plan_create(target.width, target.height, planBudget));
    if (!listPlan || !(pass ? xp_font_screen_pin_resident(fonts) : xp_font_screen_scan_pixels(fonts))) return false;
    fontGeneration = fontTableGeneration.load(std::memory_order_acquire);
    bool ready;
    bool truncated = false;
    {
      GfxRenderer::RecordScope scope(renderer, *listPlan);
      ready = xp_ui_plan_scene(listPlan.get(), &scene, target.orientation, target.clip, &bindings, &truncated);
    }
    if (!pass) {
      const bool stable = fontTableGeneration.load(std::memory_order_acquire) == fontGeneration;
      const auto admission =
          xp_font_screen_load_pixels(fonts, XP_PIXELS_KERNING, ready && stable ? listPlan.get() : nullptr);
      if (admission == XP_FONT_SCREEN_BOUND || admission == XP_FONT_SCREEN_DEGRADED) {
        if (admission == XP_FONT_SCREEN_DEGRADED)
          LOG_ERR("FBF", "List used built-in glyphs for unavailable SD characters");
        fontGeneration = fontTableGeneration.load(std::memory_order_acquire);
      }
      if (admission == XP_FONT_SCREEN_FAILED) return false;
      // The fonts moved during the capture. Record again with the resident glyphs.
      if (admission == XP_FONT_SCREEN_RELOADED) {
        listPlan.reset();
        continue;
      }
    } else if (!xp_font_screen_end(fonts)) {
      return false;
    }
    if (truncated) LOG_ERR("FBF", "List stopped at a refused item");
    if (!ready || !xp_ui_plan_ready(listPlan.get()) ||
        fontTableGeneration.load(std::memory_order_acquire) != fontGeneration)
      return false;
    return paintRows(scratch.get(), residentpanel::first(), residentpanel::firstRows());
  }
  return false;
}

bool ListBandPresentation::paintRows(uint8_t* dest, int first, int rows) {
  if (!complete || !dest || first < 0 || rows <= 0 || rows > residentpanel::height() ||
      first > residentpanel::height() - rows)
    return false;
  auto t = target;
  t.buffer = dest;
  t.bufferLen = residentpanel::stride() * rows;
  t.originY = first;
  t.rows = rows;
  t.strip = 1;
  if (raster && !raster(rasterOwner, t)) return false;
  if (!listPlan && !raster) return false;
  if (listPlan && !xp_ui_plan_replay(listPlan.get(), &t)) return false;
  for (unsigned i = 0; i < popupCount; ++i)
    if (!xp_ui_plan_replay(popupPlans[i].get(), &t)) return false;
  return true;
}

uint32_t ListBandPresentation::feed(void* ctx, uint8_t* dest, uint16_t first, uint16_t rows) {
  auto& self = *static_cast<ListBandPresentation*>(ctx);
  const bool firstBand = self.calls == 0;
  // The caller of install() has painted the first band.
  if (dest != self.scratch.get() || !rows || rows > bandRows || first + rows > residentpanel::height() ||
      (firstBand ? first != residentpanel::first() || rows != residentpanel::firstRows()
                 : !self.paintRows(dest, first, rows))) {
#if FREEINK_BAND_ONLY
    // Let the X4 owner close the transaction and retry a failed window.
    if (display.supportsProgressWindow()) return XP_DISPLAY_INVALID;
#endif
    display.abandonResidentText();
    return XP_DISPLAY_INVALID;
  }
  if ((residentpanel::forward() ? first : residentpanel::height() - first - rows) == self.completedRows)
    self.completedRows += rows;
  if (self.wireInverted) {
    for (int i = 0; i < rows * residentpanel::stride(); ++i) dest[i] = ~dest[i];
  }
  ++self.calls;
  return 0;
}

bool ListBandPresentation::prepareRaster(Raster paint, void* owner, Release release) {
  raster = paint;
  rasterOwner = owner;
  releaseRaster = release;
  XpPageTarget page{};
  renderer.pageTarget(page, false);
  target = page.glyphs;
  if (target.width != residentpanel::width() || target.height != residentpanel::height() ||
      target.stride != residentpanel::stride() || target.strip || target.scanning || target.plane != GfxRenderer::BW)
    return false;
  wireInverted = display.isInverted();
  fontGeneration = fontTableGeneration.load(std::memory_order_acquire);
  scratch = makeUniqueNoThrow<uint8_t[]>(residentpanel::bandBytes());
  return complete = scratch != nullptr;
}

bool ListBandPresentation::prepareWhite() {
  return prepareRaster(
      [](void*, const XpGlyphTarget& band) {
        memset(band.buffer, 255, band.bufferLen);
        return true;
      },
      nullptr, nullptr);
}

size_t ListBandPresentation::planBytes() const {
  size_t bytes = 0;
  if (listPlan) bytes += xp_ui_plan_bytes(listPlan.get());
  if (popupPlans) bytes += sizeof(OwnedPlan) * planCapacity + planArrayOverhead;
  for (unsigned i = 0; i < planCapacity; ++i)
    if (popupPlans[i]) bytes += xp_ui_plan_bytes(popupPlans[i].get());
  return bytes;
}

bool ListBandPresentation::reservePopupPlans(unsigned length) {
  if (planCapacity >= length) return true;
  const size_t used = planBytes();
  if (used + planArrayOverhead > planBudget || length > (planBudget - used - planArrayOverhead) / sizeof(OwnedPlan))
    return false;
  auto plans = makeUniqueNoThrow<OwnedPlan[]>(length);
  if (!plans) return false;
  for (unsigned i = 0; i < planCapacity; ++i) plans[i] = std::move(popupPlans[i]);
  popupPlans = std::move(plans);
  planCapacity = length;
  return true;
}

bool ListBandPresentation::capturePopup(const Popup& popup, unsigned index) {
  if (!reservePopupPlans(index + 1)) return false;
  popupPlans[index].reset();
  const size_t used = planBytes();
  if (used >= planBudget) return false;
  const RustRecording request{&popup, planBudget - used, &fontGeneration, listPlan != nullptr};
  popupPlans[index].reset(xp_popup_record(&request));
  return popupPlans[index] != nullptr;
}

bool ListBandPresentation::restorePopups() {
  popupsDeferred = false;
  while (popupCount < 2 && shown[popupCount].kind != Popup::Kind::Empty) {
    if (!capturePopup(shown[popupCount], popupCount)) return false;
    ++popupCount;
  }
  return true;
}

bool ListBandPresentation::submitPopup(const PopupRequest& request) {
  // No option list opens above the viewer.
  if (request.options) return false;
  unsigned index = popupCount;
  if (popupsDeferred) {
    while (index < 2 && shown[index].kind != Popup::Kind::Empty) ++index;
  }
  Popup next{};
  if (request.message) {
    next.kind = Popup::Kind::Message;
    next.message = request.message;
  } else {
    if (!index || request.progress <= INT16_MIN || request.progress > INT16_MAX) return false;
    next = shown[--index];
    if (next.kind != Popup::Kind::Message || request.progress < next.value) return false;
    // Measuring a progress label outside the metrics scope can invalidate the captured font generation.
    UiPlanMetrics measuring(renderer.isSdCardFont(UI_12_FONT_ID) ? renderer.getFontMap().raw() : nullptr);
    const auto bounds = BaseTheme::popupBounds(renderer, next.message);
    if (bounds.x != request.bounds.x || bounds.y != request.bounds.y || bounds.width != request.bounds.width ||
        bounds.height != request.bounds.height)
      return false;
    next.value = static_cast<int16_t>(request.progress);
  }
  if (index >= 2) return false;
  if (popupsDeferred) {
    // Replacing the only popup leaves the frame below it. Otherwise restore the stack.
    if (index == 0) {
      popupsDeferred = false;
    } else if (!restorePopups()) {
      return false;
    }
  }
  if (!capturePopup(next, index)) return false;
  popupCount = index + 1;
  if (!paintRows(scratch.get(), residentpanel::first(), residentpanel::firstRows()) || !install()) return false;
  request.refresh(renderer);
  if (completedRows == residentpanel::height() && complete && esp_ptr_in_drom(next.message)) shown[index] = next;
  LOG_INF("FBF", "Action popup bands=%u", calls);
  return true;
}

bool ListBandPresentation::install() {
  if (!complete || display.isInverted() != wireInverted ||
      fontTableGeneration.load(std::memory_order_acquire) != fontGeneration)
    return false;
  source = {sizeof(source),
            this,
            scratch.get(),
            static_cast<uint32_t>(residentpanel::bandBytes()),
            bandRows,
            static_cast<uint16_t>(residentpanel::width()),
            feed};
  installed = display.setResidentTextSource(&source);
  if (!installed) return false;
  if (fontTableGeneration.load(std::memory_order_acquire) != fontGeneration) {
    display.setResidentTextSource(nullptr);
    installed = false;
    return false;
  }
  return true;
}
#endif
