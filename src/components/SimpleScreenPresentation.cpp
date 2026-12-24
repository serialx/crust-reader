#include "SimpleScreenPresentation.h"
#if !defined(XP_HOME_BAND_TEST) && !defined(XP_APP_TEST)
#include "activities/util/DetailsSurface.h"
#endif

#include <Logging.h>
#include <Memory.h>

#include "PreparedStatusPreview.h"
#include "ReaderListPresentation.h"
#include "UITheme.h"

SimpleScreenPresentation::SimpleScreenPresentation(GfxRenderer& renderer, const XpUiScene& scene, XpUiPaint source,
                                                   uint32_t headerId, uint32_t footerId, Footer footer)
    : renderer(renderer), scene(scene), source(source), headerId(headerId), footerId(footerId), footer(footer) {}

SimpleScreenPresentation::~SimpleScreenPresentation() = default;

bool SimpleScreenPresentation::prepareHeader(const char* title, const char* subtitle, bool backButton) {
  for (uint16_t i = 0; i < scene.command_count; ++i) {
    const XpUiCommand& command = scene.commands[i];
    if (command.resource == headerId) {
      headerTitle = title;
      headerSubtitle = subtitle;
      headerBackButton = backButton;
      header = makeUniqueNoThrow<PreparedHeader>();
      if (!header) return false;
    }
    if (command.resource == 0x80000003u && headerId == 0x80000001u) {
      preview = makeUniqueNoThrow<PreparedStatusPreview>();
      if (!preview) return false;
    }
  }
  return true;
}

uint8_t SimpleScreenPresentation::valid(void* context, uint32_t handle, uint32_t generation) {
  auto& self = *static_cast<SimpleScreenPresentation*>(context);
  return self.source.resource_valid && self.source.resource_valid(self.source.context, handle, generation);
}

void SimpleScreenPresentation::paintResource(void* context, const XpGlyphTarget* target, const XpUiCommand* command,
                                             XpUiRect clip) {
  auto& self = *static_cast<SimpleScreenPresentation*>(context);
  if (self.preview && command->resource == 0x80000003u) {
    self.preview->paint(self.renderer);
    return;
  }
  if (command->resource == self.headerId || command->resource == self.footerId) {
    if (self.chromeClip) {
      const auto previous = self.renderer.getClipRect();
      self.renderer.setClipRect(clip.x, clip.y, clip.w, clip.h);
      self.paintChrome(*command, clip);
      self.renderer.setClipRect(previous[0], previous[1], previous[2], previous[3]);
    } else {
      self.paintChrome(*command, clip);
    }
    return;
  }
  self.source.resource(self.source.context, target, command, clip);
}

void SimpleScreenPresentation::paintChrome(const XpUiCommand& command, XpUiRect clip) {
  if (command.resource == headerId) {
    if (!header) return;
    if (!headerCaptured) {
      if (buffered) return;
      if (!headerTitle && GUI.homeThemeKind() == 3) {
        header.reset();
        return;
      }
      const auto r = command.rect;
      header->capture(renderer, Rect{r.x, r.y, r.w, r.h}, headerTitle, headerSubtitle, headerBackButton);
      headerCaptured = true;
    }
    header->paint(renderer);
    return;
  }
  if (command.resource == footerId) {
    if (!footerTheme && buffered) return;
    const auto previous = renderer.getClipRect();
    if (portraitFooterClip) {
      const int w = renderer.getScreenWidth(), h = renderer.getScreenHeight();
      switch (renderer.getOrientation()) {
        case GfxRenderer::Portrait:
          break;
        case GfxRenderer::LandscapeClockwise:
          clip = {clip.y, static_cast<int16_t>(w - clip.x - clip.w), clip.h, clip.w};
          break;
        case GfxRenderer::PortraitInverted:
          clip = {static_cast<int16_t>(w - clip.x - clip.w), static_cast<int16_t>(h - clip.y - clip.h), clip.w, clip.h};
          break;
        case GfxRenderer::LandscapeCounterClockwise:
          clip = {static_cast<int16_t>(h - clip.y - clip.h), clip.x, clip.h, clip.w};
          break;
      }
      renderer.setClipRect(clip.x, clip.y, clip.w, clip.h);
    }
    if (!footerTheme) {
      hints = footer.labels(footer.owner);
      footerTheme = &GUI;
    }
    footerTheme->drawButtonHints(renderer, hints.btn1, hints.btn2, hints.btn3, hints.btn4);
    if (portraitFooterClip) renderer.setClipRect(previous[0], previous[1], previous[2], previous[3]);
    return;
  }
}

bool SimpleScreenPresentation::prepareBands() {
  if (!buffered) return false;
#if FREEINK_DEVICE_X3 || defined(XP_APP_TEST)
  return fonts.prepareBands();
#else
  return true;
#endif
}

bool SimpleScreenPresentation::paintBand(const XpGlyphTarget& target) {
  if (!buffered) return false;
#if FREEINK_DEVICE_X3 || defined(XP_APP_TEST)
  if (!fonts.readyForBands()) return false;
#endif
  const XpUiPaint bindings{this, nullptr, nullptr, valid, paintResource};
#if defined(XP_FBF_COMPARE) && XP_FBF_COMPARE
  if (!text.beginBand()) return false;
  const bool painted = renderer.drawUiScene(scene, target, &bindings);
  return text.finishPass() && painted;
#else
  return renderer.drawUiScene(scene, target, &bindings);
#endif
}

bool SimpleScreenPresentation::paintBuffered() {
  const XpUiPaint bindings{this, nullptr, nullptr, valid, paintResource};
  if (!renderer.drawUiScene(scene, &bindings)) return false;
  buffered = true;
#if defined(XP_FBF_COMPARE) && XP_FBF_COMPARE
  if (beginComparison() && renderer.drawUiScene(scene, &bindings)) {
    while (nextComparisonBand() && renderer.drawUiScene(scene, &bindings)) {
    }
  }
  endComparison();
#endif
  return true;
}

#if FREEINK_DEVICE_X3
#include <I18n.h>
#include <xp_simple_screen.h>
#include <xp_ui_boot.h>
#include <xp_ui_network.h>

extern GfxRenderer renderer;
extern MappedInputManager mappedInputManager;

namespace {
// The Rust rasterizer borrows the target in the same allocation as its chrome.
// Keeping it off the render stack preserves the keyboard's SD font lookup margin.
struct RustScreenPresentation final : SimpleScreenPresentation {
  using SimpleScreenPresentation::SimpleScreenPresentation;
  XpPageTarget target;
};
}  // namespace

void* xp_native_simple_screen(XpSimpleScreen screen, const char* keyboardTitle, const XpUiScene* scene,
                              XpSimpleChrome* out) {
#if !FREEINK_BAND_ONLY
  if (!display.usesBandPath()) return nullptr;
#endif
  uint32_t headerId = UINT32_MAX;
  uint32_t footerId = UINT32_MAX;
  const char* title = nullptr;
  const char* trailing = nullptr;
  switch (screen) {
    case XP_SIMPLE_SPLASH:
      break;
    case XP_SIMPLE_CRASH:
      headerId = XP_UI_BOOT_HEADER;
      footerId = XP_UI_BOOT_HINTS;
      title = tr(STR_CRASH_TITLE);
      break;
    case XP_SIMPLE_KOREADER:
      headerId = 1;
      title = keyboardTitle;
      break;
    case XP_SIMPLE_KEYBOARD:
      headerId = 1;
      footerId = 2;
      title = keyboardTitle;
      break;
    case XP_SIMPLE_SETTINGS_ROOT:
      headerId = 0x80000001u;
      footerId = 0x80000002u;
      title = tr(STR_SETTINGS_TITLE);
      trailing = CROSSPOINT_VERSION;
      break;
    case XP_SIMPLE_NETWORK_MODES:
      headerId = XP_UI_NETWORK_HEADER;
      footerId = XP_UI_NETWORK_FOOTER;
      title = tr(STR_FILE_TRANSFER);
      break;
    case XP_SIMPLE_DIALOG:
      // Interval paints over its parent. Only the full-screen confirmation and message clear.
      if (scene->command_count == 0 || scene->commands[0].kind != XP_UI_CLEAR) return nullptr;
      footerId = 1001;
      break;
    default:
      return nullptr;
  }

  SimpleScreenPresentation::Footer footer{&mappedInputManager, [](const void* owner) {
                                            return static_cast<const MappedInputManager*>(owner)->mapLabels(
                                                tr(STR_BACK), tr(STR_SELECT), tr(STR_DIR_UP), tr(STR_DIR_DOWN));
                                          }};
  if (screen == XP_SIMPLE_KEYBOARD) {
    footer.labels = [](const void* owner) {
      return static_cast<const MappedInputManager*>(owner)->mapLabels(tr(STR_BACK), tr(STR_SELECT), tr(STR_DIR_LEFT),
                                                                      tr(STR_DIR_RIGHT));
    };
  }
  if (screen == XP_SIMPLE_CRASH) {
    footer.labels = [](const void* owner) {
      return static_cast<const MappedInputManager*>(owner)->mapLabels(tr(STR_BACK), "", "", "");
    };
  }
  auto presentation =
      makeUniqueNoThrow<RustScreenPresentation>(renderer, *scene, XpUiPaint{}, headerId, footerId, footer);
  if (!presentation || !presentation->prepareHeader(title, trailing, screen != XP_SIMPLE_CRASH)) return nullptr;
  if (screen == XP_SIMPLE_DIALOG) presentation->setPortraitFooterClip();
  *out = {headerId, footerId, &presentation->target};
  return presentation.release();
}

void xp_native_simple_chrome(void* context, const XpUiCommand* command, XpUiRect clip) {
  static_cast<RustScreenPresentation*>(context)->paintChrome(*command, clip);
}

void xp_native_simple_release(void* context) {
  auto* presentation = static_cast<RustScreenPresentation*>(context);
#if defined(XP_FBF_COMPARE) && XP_FBF_COMPARE
  presentation->endComparison();
#endif
  delete presentation;
}

#if defined(XP_FBF_COMPARE) && XP_FBF_COMPARE
bool SimpleScreenPresentation::beginComparison() {
  buffered = true;
  XpPageTarget page{};
  renderer.pageTarget(page);
  const auto& target = page.glyphs;
  constexpr int rows = GfxRenderer::comparisonBandRows;
  if (!prepareBands()) {
    LOG_ERR("FBF", "Screen font resources unavailable for replay");
    return false;
  }
  if (!target.buffer || target.strip || target.plane != GfxRenderer::BW) return false;
  comparisonBand = makeUniqueNoThrow<uint8_t[]>(rows * target.stride);
  if (!comparisonBand) {
    LOG_ERR("FBF", "Cannot allocate comparison band");
    return false;
  }
  reference = target.buffer;
  text.beginPreparation();
  renderer.beginStripTarget(comparisonBand.get(), 0, std::min<int32_t>(rows, target.height));
  return true;
}

bool SimpleScreenPresentation::nextComparisonBand() {
  if (!text.finishPass()) return false;
  XpPageTarget page{};
  renderer.pageTarget(page);
  const auto& target = page.glyphs;
  constexpr int rows = GfxRenderer::comparisonBandRows;
  if (comparisonRows) {
    if (memcmp(comparisonBand.get(), reference + previousRow * target.stride, comparisonRows * target.stride))
      return false;
    previousRow += comparisonRows;
    ++comparedBands;
  }
  if (previousRow >= target.height) return false;
  if (!text.beginBand()) return false;
  comparisonRows = std::min<int32_t>(rows, target.height - previousRow);
  memset(comparisonBand.get(), 0xa5, comparisonRows * target.stride);
  renderer.beginStripTarget(comparisonBand.get(), previousRow, comparisonRows);
  return true;
}

void SimpleScreenPresentation::endComparison() {
  if (!comparisonBand) return;
  renderer.endStripTarget();
  if (previousRow == display.getDisplayHeight()) {
    LOG_INF("FBF", "Compared bands=%u rows=%d last=%d", comparedBands, previousRow, comparisonRows);
  } else {
    LOG_ERR("FBF", "Simple-screen comparison failed at row %d", previousRow);
  }
}

uint8_t xp_native_simple_next_band(void* context, bool prepareText) {
  auto& screen = *static_cast<RustScreenPresentation*>(context);
  return prepareText ? screen.beginComparison() : screen.nextComparisonBand();
}
#endif
#endif

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <xp_ui_reader_chrome.h>

#include "ListBandPresentation.h"
#include "MenuPresentation.h"
#ifndef XP_HOME_BAND_TEST
#include <xp_ui_boot.h>
#include <xp_ui_settings.h>

#include "KOReaderBands.h"
#include "NavigationList.h"
#include "WifiPresentation.h"
#include "activities/settings/TextSettingsBands.h"
#include "activities/util/ConfirmationActivity.h"
#include "activities/util/ViewerBands.h"
#include "fontIds.h"
#endif
#include "SleepListSource.h"
#include "activities/RustActivityAdapter.h"
#include "activities/reader/RustReaderDrawing.h"

namespace {
struct SimpleBands {
  XpUiScene scene;
  ListBandPresentation frame;
  XpUiPaint resources;
  uint32_t headerId = UINT32_MAX;
  const char* title = nullptr;
  const char* trailing = nullptr;
  const char* name = nullptr;
  SimpleBands(GfxRenderer& renderer, const XpUiScene& view, XpUiPaint paint)
      : scene(view), frame(renderer, scene), resources(paint) {}

  static uint8_t valid(void* p, uint32_t id, uint32_t generation) {
    const auto& r = static_cast<SimpleBands*>(p)->resources;
    return r.resource_valid && r.resource_valid(r.context, id, generation);
  }
  static bool freeze(void* p, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip) {
    auto& owner = *static_cast<SimpleBands*>(p);
    if (c.resource == owner.headerId) return frame.screenHeader(c, clip, owner.title, owner.trailing, true);
    const auto& r = owner.resources;
    // The owner resolves the original labels, key definitions, and mapped footer clip during capture.
    return r.resource && frame.stamp(r.resource, r.context, c, clip);
  }
  bool prepare() {
    const XpUiPaint bindings{this, nullptr, nullptr, valid, nullptr};
    return frame.prepare(bindings, freeze, true);
  }
};

#ifndef XP_HOME_BAND_TEST
// The screen supplies the stable slot and its Rust replay binding. As for
// reader lists, a delivery borrows the rebuilt scene without installing it.
struct SimpleDelivery {
  PresentationSource::Use visit;
  void* context;
  DetachedRows* out;
  bool repeat;
  bool delivered;
};

struct SimpleBinding {
  void* slot;
  PresentationSource::Replay replay;
  SimpleDelivery* delivery;
};
static_assert(sizeof(SimpleBinding) == 12 && sizeof(SimpleDelivery) == 16 && offsetof(SimpleDelivery, repeat) == 12);
static_assert(sizeof(ListBandPresentation::Receipt) == 52 && alignof(ListBandPresentation::Receipt) == 4);

struct WifiBands : SimpleBands {
  WifiPresentation next{};
  WifiPresentation* slot = nullptr;
  using SimpleBands::SimpleBands;
};

extern "C" void* xp_wifi_capture_text(void*, XpWifiPresentedText*, PresentationSource::Replay*);

void* prepareWifiBands(const XpUiScene& scene, const XpUiPaint& resources, const char* count) {
  auto owner = makeUniqueNoThrow<WifiBands>(renderer, scene, resources);
  if (!owner) return nullptr;
  owner->name = "Wi-Fi";
  owner->headerId = XP_UI_WIFI_HEADER;
  owner->title = tr(STR_WIFI_NETWORKS);
  owner->trailing = count;
  owner->slot = static_cast<WifiPresentation*>(
      xp_wifi_capture_text(resources.context, &owner->next.text, &owner->next.receipt.source.replay));
  if (owner->slot) {
    owner->next.receipt.source.owner = resources.context;
    owner->next.receipt.commands = scene.command_count;
    owner->frame.record(owner->next.receipt);
  }
  const XpUiPaint paint{owner.get(), nullptr, nullptr, SimpleBands::valid, nullptr};
  if (!owner->frame.prepare(paint, SimpleBands::freeze, true) || !owner->frame.install()) return nullptr;
  return owner.release();
}

#endif
}  // namespace

#ifndef XP_HOME_BAND_TEST
// The Rust interval dialog copies the suspended settings list below it.
extern "C" bool xp_native_dialog_underlay(const PresentationSource* source, DetachedRows* out) {
  return RustActivityAdapter::captureDialogUnderlay(source, *out);
}

// Without a heading, forget the record in `layout`. The viewer owns the returned frame until delivery or
// installation.
extern "C" const void* xp_native_dialog_begin(void* layout, const char* heading, const char* body, uint8_t selection,
                                              DetachedRows*) {
  if (heading) return prepareConfirmationFrame(renderer, mappedInputManager, heading, body, selection).release();
  const auto* source = renderer.presentationSource();
  if (!source || static_cast<const void*>(source) != layout) return source;
  renderer.forgetPresentation(source);
  return nullptr;
}
#endif

#if !defined(XP_HOME_BAND_TEST) && !defined(XP_APP_TEST)
namespace {
struct XtcChapterBands : SimpleBands {
  using SimpleBands::SimpleBands;
  ListBandPresentation::Receipt receipt{};
};
constexpr uint32_t xtcChapterLoan = UINT32_MAX - 1;
constexpr uint32_t updateLoan = UINT32_MAX - 2;
}  // namespace

// Keep chapter-only storage out of the shared keyboard and list stack.
[[gnu::noinline]] static void* prepareXtcChapters(const XpUiScene& scene, const SimpleBinding& binding, void* labels,
                                                  void* cuts) {
  extern bool installXtcChapters(ListBandPresentation&, ListBandPresentation::Receipt&, XpChapterCuts&, void*);
  extern void* deliverXtcChapters(const void*, const XpUiScene&, void*, PresentationSource::Use, void*, DetachedRows*,
                                  bool, bool&);
  if (auto* rows = binding.delivery)
    return deliverXtcChapters(binding.slot, scene, labels, rows->visit, rows->context, rows->out, rows->repeat,
                              rows->delivered);
  auto owner = makeUniqueNoThrow<XtcChapterBands>(renderer, scene, XpUiPaint{});
  if (!owner) return nullptr;
  owner->receipt.source = {binding.slot, binding.replay};
  owner->receipt.commands = scene.command_count;
  if (!installXtcChapters(owner->frame, owner->receipt, *static_cast<XpChapterCuts*>(cuts), labels)) return nullptr;
  owner->headerId = xtcChapterLoan;
  return owner.release();
}
#endif

#ifndef XP_HOME_BAND_TEST
// Drop the dispatcher's other screen temporaries before recording a list.
static __attribute__((noinline)) void* prepareSettingsBands(const XpUiScene& scene, const SimpleBinding& binding) {
  auto& list = *static_cast<XpPaintedList*>(binding.slot);
  if (auto* rows = binding.delivery) {
    rows->delivered =
        RustActivityAdapter::deliverPaintedList(scene, list, rows->visit, rows->context, rows->out, rows->repeat);
    return nullptr;
  }
  auto owner = makeUniqueNoThrow<SimpleBands>(renderer, scene, XpUiPaint{});
  if (!owner || !RustActivityAdapter::preparePaintedList(owner->frame, scene, list, binding.replay)) return nullptr;
  owner->name = list.preview ? "StatusBarSettings" : list.section ? "Settings" : "BleSettings";
  return owner.release();
}
#endif

#ifndef XP_HOME_BAND_TEST
extern "C" bool xp_native_simple_current(void* slot) { return renderer.presentationSource() == slot; }
#endif

void* xp_native_simple_band_prepare(XpSimpleScreen screen, const void* value, size_t length, const XpUiScene* scene,
                                    const XpUiPaint* resources, void* operands) {
#ifndef XP_HOME_BAND_TEST
  if (screen == XP_SIMPLE_VIEWER) return viewer::prepare(operands, length) ? operands : nullptr;
  // The Rust record lends its rows here before any live frame is allocated.
  if (screen == XP_SIMPLE_READER_LIST && length == sizeof(XpReaderListDelivery))
    return replayReaderList(*scene, operands);
#endif
  const auto* title = static_cast<const char*>(value);
#if !defined(XP_HOME_BAND_TEST) && !defined(XP_APP_TEST)
  if (screen == XP_SIMPLE_TRANSFER) {
    extern bool deliverTransfer(void*, const XpUiScene&, const void*, PresentationSource::Use, void*, DetachedRows*,
                                bool);
    const auto* binding = static_cast<const SimpleBinding*>(operands);
    if (!binding || !binding->slot || !binding->replay || !scene || !resources) return nullptr;
    if (auto* rows = binding->delivery) {
      rows->delivered = deliverTransfer(binding->slot, *scene, resources->context, rows->visit, rows->context,
                                        rows->out, rows->repeat);
      return nullptr;
    }
  }
  if (screen == XP_SIMPLE_UPDATE) {
    extern bool prepareUpdateBands(void*, ListBandPresentation&, const XpUiScene&, PresentationSource::Replay);
    extern bool deliverUpdateBands(void*, const XpUiScene&, PresentationSource::Use, void*, DetachedRows*, bool);
    const auto* binding = static_cast<const SimpleBinding*>(operands);
    if (!binding || !binding->slot || !binding->replay || !scene || !scene->command_count) return nullptr;
    if (auto* rows = binding->delivery) {
      rows->delivered = deliverUpdateBands(binding->slot, *scene, rows->visit, rows->context, rows->out, rows->repeat);
      return nullptr;
    }
    auto owner = makeUniqueNoThrow<SimpleBands>(renderer, *scene, XpUiPaint{});
    if (!owner || !prepareUpdateBands(binding->slot, owner->frame, *scene, binding->replay)) return nullptr;
    owner->headerId = updateLoan;
    owner->resources.context = binding->slot;
    return owner.release();
  }
  if (screen == XP_SIMPLE_XTC_CHAPTERS)
    return prepareXtcChapters(*scene, *static_cast<const SimpleBinding*>(operands), resources->context,
                              const_cast<void*>(value));
#endif
  if (!display.usesBandPath() || !scene->command_count || scene->commands[0].kind != XP_UI_CLEAR) return nullptr;
#ifndef XP_HOME_BAND_TEST
#ifndef XP_APP_TEST
  if (screen == XP_SIMPLE_DETAILS) {
    const auto* binding = static_cast<const SimpleBinding*>(operands);
    if (!binding || !binding->slot || !binding->replay || !value) return nullptr;
    if (auto* rows = binding->delivery) {
      if (length == sizeof(DetailsCopy))
        rows->delivered = deliverDetailsBands(binding->slot, *static_cast<const DetailsCopy*>(value), rows->visit,
                                              rows->context, rows->out, rows->repeat);
      return nullptr;
    }
    if (length != sizeof(DetailsFrame)) return nullptr;
    auto owner = makeUniqueNoThrow<SimpleBands>(renderer, *scene, XpUiPaint{});
    if (!owner || !prepareDetailsBands(binding->slot, *static_cast<const DetailsFrame*>(value), owner->frame, *scene,
                                       binding->replay))
      return nullptr;
    owner->name = "Details";
    return owner.release();
  }
#endif
  if (screen == XP_SIMPLE_TEXT_SETTINGS) {
    if (!operands || !value || length != sizeof(textsettings::Frame)) return nullptr;
    return textsettings::present(*static_cast<const textsettings::Frame*>(value), *scene, *resources) ? operands
                                                                                                      : nullptr;
  }
  if (screen == XP_SIMPLE_PAINTED_LIST) {
    const auto* binding = static_cast<SimpleBinding*>(operands);
    if (!binding || !binding->slot || !binding->replay) return nullptr;
    return prepareSettingsBands(*scene, *binding);
  }
  if (screen == XP_SIMPLE_SPLASH) return nullptr;
  if (operands && (screen == XP_SIMPLE_SETTINGS_ROOT || screen == XP_SIMPLE_NETWORK_MODES)) {
    const auto& binding = *static_cast<SimpleBinding*>(operands);
    if (auto* rows = binding.delivery) {
      rows->delivered =
          deliverMenu(binding.slot, *scene, resources->context, rows->visit, rows->context, rows->out, rows->repeat);
      return nullptr;
    }
  }
  if (screen == XP_SIMPLE_WIFI) {
    if (!operands) return prepareWifiBands(*scene, *resources, title);
    const auto& binding = *static_cast<SimpleBinding*>(operands);
    auto& rows = *binding.delivery;
    rows.delivered = deliverWifi(binding.slot, *scene, rows.visit, rows.context, rows.out, rows.repeat);
    return nullptr;
  }
  if (screen == XP_SIMPLE_KOREADER) {
    const auto& labels = *static_cast<const XpKoLabels*>(value);
    const auto& bands = *static_cast<const KOReaderBands*>(operands);
    // A row consumer completes its loan here, without allocating a second live frame.
    if (labels.delivered) {
      *labels.delivered = bands.deliver(*scene, *resources, labels);
      return nullptr;
    }
    auto owner = makeUniqueNoThrow<SimpleBands>(renderer, *scene, *resources);
    if (!owner || !bands.prepare(owner->frame, *scene, *resources, labels)) return nullptr;
#if FREEINK_BAND_ONLY
    if (labels.windowed)
      *labels.windowed = labels.window.h && owner->frame.progressWindow(labels.window, labels.previous);
#endif
    owner->name = labels.name            ? labels.name
                  : bands.settings       ? "KOReaderSettings"
                  : bands.capacity == 32 ? "KOReaderSync"
                                         : "KOReaderAuth";
    return owner.release();
  }
  // The end owner supplies stack storage through release. Other lists allocate their frame.
  if (screen == XP_SIMPLE_READER_LIST && operands && value && length == sizeof(XpReaderListResources)) {
    const auto& args = *static_cast<const XpReaderListResources*>(value);
    if (args.kind != XP_UI_READER_END) return nullptr;
    static_assert(sizeof(SimpleBands) <= 328 && alignof(SimpleBands) <= alignof(uint64_t));
    auto* end = new (operands) SimpleBands(renderer, *scene, {});
    end->headerId = XP_UI_READER_TITLE;
    if (prepareReaderList(end->frame, *scene, *resources, args)) return end;
    std::destroy_at(end);
    return nullptr;
  }
#endif
  auto owner = makeUniqueNoThrow<SimpleBands>(renderer, *scene, *resources);
  if (!owner) return nullptr;
  // Network descriptions measure spaces between words before recording the next frame.
  UiPlanMetrics network(screen == XP_SIMPLE_NETWORK_MODES ? renderer.getFontMap().raw() : nullptr);
  network.measureSpace(UI_10_FONT_ID);
  switch (screen) {
    case XP_SIMPLE_SETTINGS_ROOT:
#ifndef XP_HOME_BAND_TEST
      if (operands) {
        const auto& binding = *static_cast<SimpleBinding*>(operands);
        recordMenu(owner->frame, *scene, binding.slot, binding.replay);
      }
#endif
      owner->name = "Settings root";
      owner->headerId = 0x80000001u;
      owner->title = tr(STR_SETTINGS_TITLE);
      owner->trailing = CROSSPOINT_VERSION;
      break;
#if !defined(XP_HOME_BAND_TEST) && !defined(XP_APP_TEST)
    case XP_SIMPLE_TRANSFER: {
      extern bool recordTransfer(ListBandPresentation&, const XpUiScene&, void*, PresentationSource::Replay,
                                 const char*&);
      const auto& binding = *static_cast<const SimpleBinding*>(operands);
      if (!recordTransfer(owner->frame, *scene, binding.slot, binding.replay, owner->name)) return nullptr;
      return owner.release();
    }
#endif
    case XP_SIMPLE_NETWORK_MODES:
      owner->name = "Network modes";
#ifndef XP_HOME_BAND_TEST
      if (operands) {
        const auto& binding = *static_cast<SimpleBinding*>(operands);
        auto* rows = recordMenu(owner->frame, *scene, binding.slot, binding.replay);
        if (!owner->frame.collect(*resources, true) || !owner->frame.freezeResources(freezeNetworkModeRow, rows) ||
            !owner->frame.install())
          return nullptr;
        return owner.release();
      }
#endif
      owner->headerId = XP_UI_NETWORK_HEADER;
      owner->title = tr(STR_FILE_TRANSFER);
      break;
    case XP_SIMPLE_WIFI:
      owner->name = "Wi-Fi";
      owner->headerId = XP_UI_WIFI_HEADER;
      owner->title = tr(STR_WIFI_NETWORKS);
      owner->trailing = title;
      break;
    case XP_SIMPLE_READER_LIST: {
#ifndef XP_HOME_BAND_TEST
      if (!value || length != sizeof(XpReaderListResources)) return nullptr;
      const auto& args = *static_cast<const XpReaderListResources*>(value);
      if (args.delivery) {
        if (!deliverReaderList(*scene, *resources, args)) return nullptr;
        owner->name = nullptr;
      } else {
        if (!prepareReaderList(owner->frame, *scene, *resources, args)) return nullptr;
        owner->name = args.frozen ? "Menu percent" : "Reader list";
      }
      return owner.release();
#else
      return nullptr;
#endif
    }
    default:
      return nullptr;
  }
  if (!owner->prepare() || !owner->frame.install()) return nullptr;
#ifndef XP_HOME_BAND_TEST
  if (screen == XP_SIMPLE_SETTINGS_ROOT && owner->frame.homeTitle) {
    auto& cut = *owner->frame.homeTitle;
    cut.resource = reinterpret_cast<uintptr_t>(owner->title);
    cut.generation = fontTableGeneration.load(std::memory_order_acquire);
    owner->frame.homeTitle = nullptr;
  }
#endif
  return owner.release();
}

#ifndef XP_HOME_BAND_TEST
extern "C" void* xp_native_wifi_commit(void* frame, void** slot) {
  auto* wifi = static_cast<WifiBands*>(frame);
  *slot = wifi->slot;
  wifi->frame.publishRecord();
  return &wifi->next;
}

extern "C" void xp_native_wifi_relocate(void* slot, const void* next) {
  auto* shown = new (slot) WifiPresentation(*static_cast<const WifiPresentation*>(next));
  renderer.publishPresentation(&shown->receipt.source);
}
#endif

void xp_native_simple_band_release(void* ptr) {
  auto* owner = static_cast<SimpleBands*>(ptr);
#ifndef XP_HOME_BAND_TEST
#ifndef XP_APP_TEST
  if (owner->headerId == updateLoan) {
    extern void commitUpdateBands(void*, unsigned);
    commitUpdateBands(owner->resources.context, owner->frame.bands());
    delete owner;
    return;
  }
  if (owner->headerId == xtcChapterLoan) {
    // Rust passed the bank that input stopped reading when it published the hits.
    auto* chapters = static_cast<XtcChapterBands*>(owner);
    auto* shown = new (chapters->receipt.source.owner) ListBandPresentation::Receipt(chapters->receipt);
    renderer.publishPresentation(&shown->source);
    LOG_INF("FBF", "XtcReaderChapterSelection bands=%u", chapters->frame.bands());
    delete chapters;
    return;
  }
#endif
  if (owner->headerId == XP_UI_READER_TITLE) {
    owner->frame.publishRecord();
    LOG_INF("FBF", "End of book bands=%u", owner->frame.bands());
    std::destroy_at(owner);
    return;
  }
  if (owner->headerId == XP_UI_WIFI_HEADER) {
    auto* wifi = static_cast<WifiBands*>(owner);
    LOG_INF("FBF", "Wi-Fi bands=%u", wifi->frame.bands());
    delete wifi;
    return;
  }
  owner->frame.publishRecord();
#endif
  if (owner->name) LOG_INF("FBF", "%s bands=%u", owner->name, owner->frame.bands());
  delete owner;
}
#endif
