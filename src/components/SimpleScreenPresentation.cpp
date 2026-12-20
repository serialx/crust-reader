#include "SimpleScreenPresentation.h"
#if !defined(XP_HOME_BAND_TEST) && !defined(XP_APP_TEST)
#include "activities/util/DetailsSurface.h"
#endif

#include <Logging.h>
#include <Memory.h>

#include "PreparedStatusPreview.h"
#include "ReaderListPresentation.h"
#include "UITheme.h"
#include "util/QrUtils.h"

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
#include <xp_ui_settings.h>

#include "BootSplashPresentation.h"
#include "KOReaderBands.h"
#include "NavigationList.h"
#include "WifiPresentation.h"
#include "activities/settings/TextSettingsBands.h"
#include "activities/util/ConfirmationActivity.h"
#include "activities/util/ViewerBands.h"
#include "fontIds.h"
#include "images/Logo120.h"
#endif
#include "SleepListSource.h"
#include "activities/OwnedLegacyActivity.h"
#include "activities/RustActivityAdapter.h"
#include "activities/reader/RustReaderDrawing.h"
#include "activities/util/KeyboardEntryActivity.h"

bool captureRestoredPercentPage(const void* reader, DetachedRows& rows, bool repeat);
extern "C" void* xp_keyboard_last_image(void*);
extern "C" bool xp_keyboard_image_rows(const void*, void*);
extern "C" void xp_keyboard_release_image(void*);

namespace {
struct SimpleBands {
  XpUiScene scene;
  ListBandPresentation frame;
  XpUiPaint resources;
  uint32_t headerId = UINT32_MAX;
  const char* title = nullptr;
  const char* trailing = nullptr;
  const char* name = nullptr;
  const uint8_t* qr = nullptr;
  size_t qrLength = 0;
#ifndef XP_HOME_BAND_TEST
  DetachedRows underlay;
#endif
  SimpleBands(GfxRenderer& renderer, const XpUiScene& view, XpUiPaint paint)
      : scene(view), frame(renderer, scene), resources(paint) {}

  static uint8_t valid(void* p, uint32_t id, uint32_t generation) {
    const auto& r = static_cast<SimpleBands*>(p)->resources;
    return r.resource_valid && r.resource_valid(r.context, id, generation);
  }
  static bool freeze(void* p, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip) {
    auto& owner = *static_cast<SimpleBands*>(p);
    if (c.resource == owner.headerId) return frame.screenHeader(c, clip, owner.title, owner.trailing, true);
    if (owner.qr && c.resource == 1004) return QrUtils::freeze(frame, renderer, owner.qr, owner.qrLength, c, clip);
    const auto& r = owner.resources;
    // The owner resolves the original labels, key definitions, and mapped footer clip during capture.
    return r.resource && frame.stamp(r.resource, r.context, c, clip);
  }
  bool prepare(XpSimpleScreen screen) {
    const XpUiPaint bindings{this, nullptr, nullptr, valid, nullptr};
    UiPlanMetrics metrics(screen == XP_SIMPLE_KEYBOARD ? renderer.getFontMap().raw() : nullptr);
    // Keyboard tips measure spaces before recording the next frame.
    if (screen == XP_SIMPLE_KEYBOARD) metrics.measureSpace(SMALL_FONT_ID);
    return frame.prepare(bindings, freeze, true);
  }
};

#ifndef XP_HOME_BAND_TEST
// The command arena and strings belong to Rust until release. Only the
// panic reason (RTC or translation table) can outlive the preparation.
struct StartupLabels {
  const char* panic;
  const char* text[16];
  const char* lookup(uint32_t h) const {
    if (h >= XP_UI_BOOT_VERSION && h <= XP_UI_BOOT_SUBTITLE) return text[h - XP_UI_BOOT_VERSION];
    if (h == XP_UI_BOOT_REASON) return text[0];
    if (h >= XP_UI_BOOT_DESCRIPTION && h < XP_UI_BOOT_DESCRIPTION + 10) return text[1 + h - XP_UI_BOOT_DESCRIPTION];
    if (h >= XP_UI_BOOT_PANIC && h < XP_UI_BOOT_PANIC + 5) return text[11 + h - XP_UI_BOOT_PANIC];
    return nullptr;
  }

  static bool freeze(void* p, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip) {
    auto& labels = *static_cast<const StartupLabels*>(p);
    switch (c.resource) {
      case XP_UI_BOOT_HEADER:
        return frame.screenHeader(c, clip, tr(STR_CRASH_TITLE), nullptr, false);
      case XP_UI_BOOT_HINTS:
        return frame.footer(c, clip, mappedInputManager.mapLabels(tr(STR_BACK), "", "", ""));
      case XP_UI_BOOT_LOGO:
        return frame.stamp(
            [](void*, const XpGlyphTarget*, const XpUiCommand* command, XpUiRect) {
              const auto r = command->rect;
              renderer.drawImage(Logo120, r.x, r.y, r.w, r.h);
            },
            nullptr, c, clip);
      default:
        return frame.text(c, clip, labels.lookup(c.resource));
    }
  }
};

struct CrashRecord {
  ListBandPresentation::Receipt receipt;
  const char* panic;

  static bool replay(void* raw, PresentationSource::Use use, void* context, DetachedRows* rows, bool) {
    auto& record = *static_cast<const CrashRecord*>(raw);
    if (renderer.presentationSource() != &record.receipt.source) return false;
    const auto& m = UITheme::getInstance().getMetrics();
    const int width = renderer.getScreenWidth() - 2 * m.contentSidePadding;
    const auto description = renderer.wrappedText(UI_10_FONT_ID, tr(STR_CRASH_DESCRIPTION), width, 10);
    const auto panic = renderer.wrappedText(UI_10_FONT_ID, record.panic, width, 5);
    auto commands = makeUniqueNoThrow<XpUiCommand[]>(19);
    if (!commands) return false;
    XpUiBootLayout layout{};
    layout.screen = {0, 0, static_cast<int16_t>(renderer.getScreenWidth()),
                     static_cast<int16_t>(renderer.getScreenHeight())};
    layout.title_font = UI_10_FONT_ID;
    layout.side_padding = m.contentSidePadding;
    layout.top_padding = m.topPadding;
    layout.header_height = m.headerHeight;
    layout.spacing = m.verticalSpacing;
    layout.line_height = renderer.getLineHeight(UI_10_FONT_ID);
    layout.view = XP_UI_BOOT_CRASH;
    layout.description_lines = description.size();
    layout.panic_lines = panic.size();
    const XpUiBootMetrics metrics{nullptr, [](void*, uint32_t, int32_t, uint8_t) -> int32_t { return -1; }};
    const XpUiBuffer buffer{commands.get(), nullptr, 19, 0};
    XpUiScene scene{};
    if (!xp_ui_boot_view(&layout, &metrics, &buffer, &scene) || scene.command_count != record.receipt.commands)
      return false;
    StartupLabels labels{record.panic, {tr(STR_CRASH_REASON)}};
    for (size_t i = 0; i < description.size(); ++i) labels.text[1 + i] = description[i].c_str();
    for (size_t i = 0; i < panic.size(); ++i) labels.text[11 + i] = panic[i].c_str();
    XpUiPaint paint{&labels, nullptr, nullptr,
                    [](void* p, uint32_t id, uint32_t gen) -> uint8_t {
                      return gen == 1 && (id == XP_UI_BOOT_HEADER || id == XP_UI_BOOT_HINTS ||
                                          static_cast<StartupLabels*>(p)->lookup(id));
                    },
                    nullptr};
    auto frame = makeUniqueNoThrow<ListBandPresentation>(renderer, scene);
    if (!frame) return false;
    frame->replay(record.receipt);
    return frame->prepare(paint, StartupLabels::freeze, true) && frame->reproducesOriginal() &&
           ListBandPresentation::deliver(std::move(frame), use, context, rows);
  }
};
static_assert(sizeof(CrashRecord) <= 20 * sizeof(uint32_t) && alignof(CrashRecord) <= alignof(uint32_t));
static_assert(offsetof(CrashRecord, receipt) == 0 && offsetof(ListBandPresentation::Receipt, source) == 0);

struct StartupBands : SimpleBands {
  using SimpleBands::SimpleBands;
  CrashRecord next{};
  CrashRecord* slot = nullptr;
};

[[gnu::noinline]] void* prepareStartupBands(const XpUiScene& scene, const XpUiPaint& paint, void* slot) {
  auto owner = makeUniqueNoThrow<StartupBands>(renderer, scene, paint);
  if (!owner) return nullptr;
  owner->headerId = XP_UI_BOOT_HEADER;
  if (slot) {
    owner->slot = static_cast<CrashRecord*>(slot);
    owner->next.panic = static_cast<const StartupLabels*>(paint.context)->panic;
    owner->next.receipt.source = {slot, CrashRecord::replay};
    owner->next.receipt.commands = scene.command_count;
    owner->frame.record(owner->next.receipt);
  } else {
    owner->next.receipt.source = {&renderer, BootSplashPresentation::replay};
  }
  if (!owner->frame.prepare(paint, StartupLabels::freeze, slot != nullptr) || !owner->frame.install()) return nullptr;
  return owner.release();
}

struct WifiBands : SimpleBands {
  WifiPresentation next{};
  WifiPresentation* slot = nullptr;
  using SimpleBands::SimpleBands;
};

void* prepareWifiBands(const XpUiScene& scene, const XpUiPaint& resources, const char* count) {
  auto owner = makeUniqueNoThrow<WifiBands>(renderer, scene, resources);
  if (!owner) return nullptr;
  owner->name = "Wi-Fi";
  owner->headerId = XP_UI_WIFI_HEADER;
  owner->title = tr(STR_WIFI_NETWORKS);
  owner->trailing = count;
  owner->slot = static_cast<WifiPresentation*>(xp_wifi_capture_text(resources.context, &owner->next.text));
  if (owner->slot) {
    owner->next.receipt.source = {resources.context, WifiPresentation::replay};
    owner->next.receipt.commands = scene.command_count;
    owner->frame.record(owner->next.receipt);
  }
  const XpUiPaint paint{owner.get(), nullptr, nullptr, SimpleBands::valid, nullptr};
  if (!owner->frame.prepare(paint, SimpleBands::freeze, true) || !owner->frame.install()) return nullptr;
  return owner.release();
}

// The message owner keeps the terminated text; its two-command work area holds this record.
struct MessagePresentation {
  ListBandPresentation::Receipt receipt;
  const char* text;
  int16_t x, y;
  uint8_t style;
  static bool describe(void* p, const XpUiCommand&, SleepListLeaf& leaf) {
    leaf.labels[0] = static_cast<MessagePresentation*>(p)->text;
    return true;
  }
  static bool replay(void* p, PresentationSource::Use use, void* context, DetachedRows* detached, bool repeat) {
    auto& message = *static_cast<MessagePresentation*>(p);
    XpUiCommand commands[2]{};
    auto& clear = commands[0];
    clear.rect = {0, 0, static_cast<int16_t>(renderer.getScreenWidth()),
                  static_cast<int16_t>(renderer.getScreenHeight())};
    clear.kind = XP_UI_CLEAR;
    clear.paint = 1;
    auto& label = commands[1];
    label.kind = XP_UI_TEXT_HANDLE;
    label.resource = label.generation = 1;
    label.font = UI_10_FONT_ID;
    label.style = message.style;
    label.rect = {message.x, message.y, 0, 0};
    if (repeat && detached) return captureSleepList(renderer, commands, 2, message.receipt, p, describe, *detached);
    XpUiScene scene{commands, nullptr, nullptr, 1, 2, 0, 0, XP_UI_NONE, 0};
    auto frame = makeUniqueNoThrow<ListBandPresentation>(renderer, scene);
    if (!frame) return false;
    frame->replay(message.receipt);
    UiPlanMetrics metrics(renderer.getFontMap().raw());
    XpUiPaint paint{p, nullptr, nullptr,
                    [](void*, uint32_t id, uint32_t gen) -> uint8_t { return id == 1 && gen == 1; }, nullptr};
    if (!frame->prepare(
            paint,
            [](void* raw, ListBandPresentation& f, const XpUiCommand& c, XpUiRect clip) {
              return f.text(c, clip, static_cast<MessagePresentation*>(raw)->text);
            },
            true) ||
        !frame->reproducesOriginal())
      return false;
    return ListBandPresentation::deliver(std::move(frame), use, context, detached);
  }
  static bool record(SimpleBands& bands, const XpUiScene& scene, void* storage) {
    static_assert(sizeof(MessagePresentation) <= 2 * sizeof(XpUiCommand));
    static_assert(alignof(MessagePresentation) <= alignof(XpUiCommand));
    if (!storage || scene.command_count != 2 || !scene.text || scene.commands[1].kind != XP_UI_TEXT ||
        scene.commands[1].font != UI_10_FONT_ID)
      return false;
    const auto& command = scene.commands[1];
    auto* message = new (storage) MessagePresentation{};
    message->text = reinterpret_cast<const char*>(scene.text + command.text_start);
    message->x = command.rect.x;
    message->y = command.rect.y;
    message->style = command.style;
    message->receipt.source = {message, replay};
    message->receipt.commands = 2;
    bands.frame.record(message->receipt);
    return true;
  }
};

struct DialogFrame {
  void* layout;
  const void* parent;
  const void* owner;
  const char* (*label)(const void*, const void*, uint32_t);
};

struct DialogPresentation {
  ListBandPresentation::Receipt receipt;
  const XpUiCommand* commands;
  const void* parent;
  const void* owner;
  const char* (*label)(const void*, const void*, uint32_t);

  bool reader;
  static bool captureParent(bool reader, const void* parent, DetachedRows& rows, bool repeat) {
    return reader ? captureRestoredPercentPage(parent, rows, repeat)
                  : RustActivityAdapter::captureDialogUnderlay(static_cast<const PresentationSource*>(parent), rows);
  }
  static bool describe(void* p, const XpUiCommand& command, SleepListLeaf& leaf) {
    auto& dialog = *static_cast<DialogPresentation*>(p);
    if (dialog.reader && command.resource == 41) {
      leaf.kind = SleepListLeaf::Kind::Icon;
      leaf.icon = freeink::ui::lucideDeleteIcon28();
      return true;
    }
    const bool keypad = dialog.reader && command.resource == 42;
    if (!keypad && command.resource != 1001) {
      leaf.labels[0] = dialog.label(dialog.owner, dialog.parent, command.resource);
      return leaf.labels[0] != nullptr;
    }
    leaf.kind = SleepListLeaf::Kind::Custom;
    for (unsigned i = 0; i < 4; ++i) leaf.labels[i] = dialog.label(dialog.owner, dialog.parent, 1001 + i);
    if (dialog.reader) {
      const auto mapped =
          keypad ? mappedInputManager.mapDirectionalLabels(leaf.labels[0], leaf.labels[1], "<", ">", "^", "v")
                 : mappedInputManager.mapLabels(leaf.labels[0], leaf.labels[1], leaf.labels[2], leaf.labels[3]);
      leaf.kind = SleepListLeaf::Kind::Footer;
      leaf.labels[0] = mapped.btn1;
      leaf.labels[1] = mapped.btn2;
      leaf.labels[2] = mapped.btn3;
      leaf.labels[3] = mapped.btn4;
      return true;
    }
    leaf.custom = [](GfxRenderer&, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip,
                     const SleepListLeaf& leaf) {
      return frame.stamp(
          [](void* raw, const XpGlyphTarget*, const XpUiCommand*, XpUiRect clip) {
            const auto& leaf = *static_cast<const SleepListLeaf*>(raw);
            XpAppText labels[4]{};
            for (unsigned i = 0; i < 4; ++i) {
              if (leaf.labels[i])
                labels[i] = {reinterpret_cast<const uint8_t*>(leaf.labels[i]), strlen(leaf.labels[i])};
            }
            drawReaderUtilityFooter(renderer, mappedInputManager, clip, labels);
          },
          const_cast<SleepListLeaf*>(&leaf), c, clip);
    };
    return true;
  }
  static bool replay(void* p, PresentationSource::Use use, void* context, DetachedRows* detached, bool) {
    auto& dialog = *static_cast<DialogPresentation*>(p);
    DetachedRows base, result;
    if (dialog.parent && !captureParent(dialog.reader, dialog.parent, base, true)) return false;
    if (!captureSleepList(renderer, dialog.commands, dialog.receipt.commands, dialog.receipt, p, describe, result,
                          base ? &base : nullptr))
      return false;
    PresentationSource::deliver(result, use, context, detached);
    return true;
  }
  static bool record(SimpleBands& bands, const XpUiScene& scene, const DialogFrame& args, bool reader) {
    static_assert(sizeof(DialogPresentation) <= sizeof(XpUiUtilityLayout));
    static_assert(alignof(DialogPresentation) <= alignof(XpUiUtilityLayout));
    const bool floating = scene.commands[0].kind != XP_UI_CLEAR;
    if (floating) {
      if (!args.parent || !captureParent(reader, args.parent, bands.underlay, false)) return false;
      bands.frame.useDetachedUnderlay(bands.underlay);
      bands.name = reader ? "Reader percent" : "Floating interval";
    }
    auto* dialog = new (args.layout) DialogPresentation{};
    dialog->reader = reader;
    dialog->parent = floating ? args.parent : nullptr;
    dialog->commands = scene.commands;
    dialog->owner = args.owner;
    dialog->label = args.label;
    dialog->receipt.commands = scene.command_count;
    dialog->receipt.source = {dialog, replay};
    bands.frame.record(dialog->receipt);
    return true;
  }
};

class DeleteConfirmationOrigin final : public NavigationList {
  const uint8_t selection;
  std::unique_ptr<char[]> title;

 public:
  DeleteConfirmationOrigin(const ListBandPresentation::Receipt& shown, uint8_t selection, std::unique_ptr<char[]> title)
      : NavigationList(::renderer, shown), selection(selection), title(std::move(title)) {}

 private:
  bool rebuild(DetachedRows& rows) override {
    auto frame =
        prepareConfirmationFrame(renderer, mappedInputManager, tr(STR_DELETE_ITEM_CONFIRM), title.get(), selection);
    if (!frame) return false;
    frame->replay(receipt);
    return frame->reproducesOriginal() && ListBandPresentation::deliver(std::move(frame), nullptr, nullptr, &rows);
  }
};
struct QrPresentation {
  ListBandPresentation::Receipt receipt;
  const XpUiCommand* commands;
  const char* payload;
  size_t length;

  static bool describe(void* p, const XpUiCommand& command, SleepListLeaf& leaf) {
    auto& qr = *static_cast<QrPresentation*>(p);
    switch (command.resource) {
      case 1000:
        leaf.kind = SleepListLeaf::Kind::Header;
        leaf.labels[0] = tr(STR_DISPLAY_QR);
        leaf.back = true;
        return true;
      case 1001:
        leaf.kind = SleepListLeaf::Kind::Custom;
        leaf.labels[0] = tr(STR_BACK);
        leaf.custom = [](GfxRenderer&, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip,
                         const SleepListLeaf& footer) {
          return frame.stamp(
              [](void* p, const XpGlyphTarget*, const XpUiCommand*, XpUiRect clip) {
                const auto* back = static_cast<const char*>(p);
                const XpAppText labels[] = {{reinterpret_cast<const uint8_t*>(back), strlen(back)}, {}, {}, {}};
                drawReaderUtilityFooter(renderer, mappedInputManager, clip, labels);
              },
              const_cast<char*>(footer.labels[0]), c, clip);
        };
        return true;
      case 1004:
        leaf.kind = SleepListLeaf::Kind::Bytes;
        leaf.labels[0] = qr.payload;
        leaf.bytes.size = qr.length;
        leaf.custom = [](GfxRenderer& renderer, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip,
                         const SleepListLeaf& qr) {
          return QrUtils::freezeForReplay(frame, renderer, reinterpret_cast<const uint8_t*>(qr.labels[0]),
                                          qr.bytes.size, c, clip);
        };
        return true;
      default:
        return false;
    }
  }

  static bool replay(void* p, PresentationSource::Use use, void* context, DetachedRows* detached, bool) {
    auto& self = *static_cast<QrPresentation*>(p);
    DetachedRows scene;
    if (!captureSleepList(renderer, self.commands, self.receipt.commands, self.receipt, p, describe, scene))
      return false;
    PresentationSource::deliver(scene, use, context, detached);
    return true;
  }

  static void record(ListBandPresentation& frame, const XpUiScene& scene, const char* data, size_t size, void* layout) {
    static_assert(sizeof(QrPresentation) <= sizeof(XpUiUtilityLayout));
    static_assert(alignof(QrPresentation) <= alignof(XpUiUtilityLayout));
    auto* item = new (layout) QrPresentation{};
    item->commands = scene.commands;
    item->payload = data;
    item->length = size;
    item->receipt.commands = scene.command_count;
    item->receipt.source = {item, replay};
    frame.record(item->receipt);
  }
};

struct KeyboardReplay {
  ListBandPresentation::Receipt original{};
  std::unique_ptr<void, decltype(&xp_keyboard_release_image)> image{nullptr, xp_keyboard_release_image};
  DetachedRows pixels;
  GfxRenderer::Orientation orientation;

  static bool prepare(void* raw) {
    auto& self = *static_cast<KeyboardReplay*>(raw);
    if (self.pixels) return true;
    const auto saved = renderer.getOrientation();
    renderer.setOrientation(self.orientation);
    const bool ok = xp_keyboard_image_rows(self.image.get(), &self);
    renderer.setOrientation(saved);
    return ok;
  }
  static const uint8_t* band(void* raw, int first, int count) {
    return static_cast<KeyboardReplay*>(raw)->pixels.band(first, count);
  }
  static bool capture(void* activity, PresentationSource::Use use, void* context, DetachedRows* out, bool) {
    auto* keyboard = static_cast<KeyboardHardware*>(activity);
    auto* saved = keyboard->lastKeyboard();
    auto recipe = makeUniqueNoThrow<KeyboardReplay>();
    if (!saved || !recipe) return false;
    recipe->original = *saved;
    recipe->orientation = renderer.getOrientation();
    recipe->image.reset(xp_keyboard_last_image(activity));
    if (!recipe->image || !prepare(recipe.get())) return false;
    if (out) {
      static constexpr DetachedRows::Operations ops{band, [](void* p) { delete static_cast<KeyboardReplay*>(p); },
                                                    prepare,
                                                    [](void* p) { static_cast<KeyboardReplay*>(p)->pixels.reset(); }};
      out->adopt(recipe.release(), ops);
    } else {
      PresentationRows rows{recipe.get(), [](void* p, uint8_t* dest, int first, int count) {
                              memcpy(dest, band(p, first, count), count * residentpanel::stride());
                              return true;
                            }};
      use(context, rows);
    }
    return true;
  }
};
#endif
}  // namespace

#ifndef XP_HOME_BAND_TEST
extern "C" const void* xp_native_dialog_begin(void* layout, void* object, uint8_t selection) {
  // A viewer owns the rebuilt underlay until delivery or installation.
  if (!layout)
    return prepareConfirmationFrame(renderer, mappedInputManager, tr(STR_SET_SLEEP_COVER_CONFIRM),
                                    static_cast<const char*>(object), selection)
        .release();
  const auto* source = renderer.presentationSource();
  if (source && static_cast<const void*>(source) == layout) {
    const auto& dialog = *static_cast<const DialogPresentation*>(layout);
    const auto* parent = dialog.parent;
    if (selection <= 1 && !parent) {
      const char* body = dialog.label(dialog.owner, nullptr, 2);
      if (body) {
        const size_t length = strlen(body) + 1;
        if (auto copy = makeUniqueNoThrow<char[]>(length)) {
          memcpy(copy.get(), body, length);
          NavigationList::handoff(
              renderer, new (std::nothrow) DeleteConfirmationOrigin(dialog.receipt, selection, std::move(copy)));
        }
      }
    }
    renderer.forgetPresentation(source);
    return static_cast<const PresentationSource*>(parent);
  }
  return source;
}

extern "C" bool xp_native_keyboard_rows(void* raw, const char* title, const XpUiScene* scene,
                                        const XpUiPaint* resources) {
  auto& replay = *static_cast<KeyboardReplay*>(raw);
  auto owner = makeUniqueNoThrow<SimpleBands>(renderer, *scene, *resources);
  if (!owner) return false;
  owner->headerId = 1;
  owner->title = title;
  owner->frame.replay(replay.original, false);
  return owner->prepare(XP_SIMPLE_KEYBOARD) && owner->frame.reproducesOriginal() &&
         owner->frame.releaseDetachedRows(replay.pixels);
}

#endif

#if !defined(XP_HOME_BAND_TEST) && !defined(XP_APP_TEST)
namespace {
struct XtcChapterBands : SimpleBands {
  using SimpleBands::SimpleBands;
  ListBandPresentation::Receipt receipt{};
  XpChapterCuts* cuts = nullptr;
  unsigned bank = 0;
};
constexpr uint32_t xtcChapterLoan = UINT32_MAX - 1;
constexpr uint32_t updateLoan = UINT32_MAX - 2;
}  // namespace

// Keep chapter-only storage out of the shared keyboard and list stack.
[[gnu::noinline]] static void* prepareXtcChapters(const XpUiScene* scene, void* operands, const void* value,
                                                  unsigned bank) {
  extern void xtcChapterCuts(void*, XpChapterCuts*);
  extern bool installXtcChapters(void*, XpChapterCuts&, const XpUiScene&, ListBandPresentation&,
                                 ListBandPresentation::Receipt&);
  auto* cuts = static_cast<XpChapterCuts*>(const_cast<void*>(value));
  if (!scene) {
    xtcChapterCuts(operands, cuts);
    return nullptr;
  }
  auto owner = makeUniqueNoThrow<XtcChapterBands>(renderer, *scene, XpUiPaint{});
  if (!owner || !installXtcChapters(operands, *cuts, *scene, owner->frame, owner->receipt)) return nullptr;
  owner->headerId = xtcChapterLoan;
  owner->bank = bank;
  owner->cuts = cuts;
  return owner.release();
}

void* prepareXtcError(const XpUiScene& scene, const XpUiPaint& paint, ListBandPresentation::Freeze capture) {
  auto owner = makeUniqueNoThrow<SimpleBands>(renderer, scene, XpUiPaint{});
  if (!owner || !owner->frame.prepare(paint, capture, true) || !owner->frame.install()) return nullptr;
  return owner.release();
}
#endif

#ifndef XP_HOME_BAND_TEST
// Drop the dispatcher's other screen temporaries before recording a list.
static __attribute__((noinline)) void* prepareSettingsBands(const XpUiScene& scene, XpPaintedList& list) {
  auto owner = makeUniqueNoThrow<SimpleBands>(renderer, scene, XpUiPaint{});
  if (!owner || !RustActivityAdapter::preparePaintedList(owner->frame, scene, list)) return nullptr;
  owner->name = list.preview ? "StatusBarSettings" : list.section ? "Settings" : "BleSettings";
  return owner.release();
}
#endif

void* xp_native_simple_band_prepare(XpSimpleScreen screen, const void* value, size_t length, const XpUiScene* scene,
                                    const XpUiPaint* resources, void* operands) {
#ifndef XP_HOME_BAND_TEST
  if (screen == XP_SIMPLE_VIEWER) return viewer::prepare(operands, length) ? operands : nullptr;
#endif
  const auto* title = static_cast<const char*>(value);
#if !defined(XP_HOME_BAND_TEST) && !defined(XP_APP_TEST)
  if (screen == XP_SIMPLE_UPDATE) {
    extern bool prepareUpdateBands(void*, ListBandPresentation&, const XpUiScene&);
    if (!operands || !scene || !scene->command_count) return nullptr;
    auto owner = makeUniqueNoThrow<SimpleBands>(renderer, *scene, XpUiPaint{});
    if (!owner || !prepareUpdateBands(operands, owner->frame, *scene)) return nullptr;
    owner->headerId = updateLoan;
    owner->resources.context = operands;
    return owner.release();
  }
  if (screen == XP_SIMPLE_XTC_ERROR) {
    extern void* xtcError(const char*, void*);
    return xtcError(title, operands);
  }
  if (screen == XP_SIMPLE_XTC_CHAPTERS) return prepareXtcChapters(scene, operands, value, length);
#endif
  if (!display.usesBandPath() || !scene->command_count ||
      (scene->commands[0].kind != XP_UI_CLEAR &&
       ((screen != XP_SIMPLE_DIALOG && screen != XP_SIMPLE_PERCENT) || !operands)))
    return nullptr;
#ifndef XP_HOME_BAND_TEST
#ifndef XP_APP_TEST
  if (screen == XP_SIMPLE_DETAILS) {
    if (!operands || !value || length != sizeof(DetailsFrame)) return nullptr;
    auto owner = makeUniqueNoThrow<SimpleBands>(renderer, *scene, XpUiPaint{});
    if (!owner || !prepareDetailsBands(operands, *static_cast<const DetailsFrame*>(value), owner->frame, *scene))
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
    if (!operands || length != sizeof(XpPaintedList)) return nullptr;
    auto& list = *static_cast<XpPaintedList*>(operands);
    return prepareSettingsBands(*scene, list);
  }
  if (screen == XP_SIMPLE_SPLASH || screen == XP_SIMPLE_CRASH) return prepareStartupBands(*scene, *resources, operands);
  if (screen == XP_SIMPLE_WIFI) return prepareWifiBands(*scene, *resources, title);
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
    case XP_SIMPLE_KEYBOARD:
#ifndef XP_HOME_BAND_TEST
      if (operands) {
        if (auto* receipt = static_cast<KeyboardHardware*>(operands)->lastKeyboard()) {
          *receipt = ListBandPresentation::Receipt{};
          receipt->source = {operands, KeyboardReplay::capture};
          owner->frame.record(*receipt);
        }
      }
#endif
      owner->name = "Keyboard";
      owner->headerId = 1;
      owner->title = title;
      break;
    case XP_SIMPLE_SETTINGS_ROOT:
#ifndef XP_HOME_BAND_TEST
      if (operands) recordSettingsRoot(owner->frame, *scene, operands);
#endif
      owner->name = "Settings root";
      owner->headerId = 0x80000001u;
      owner->title = tr(STR_SETTINGS_TITLE);
      owner->trailing = CROSSPOINT_VERSION;
      break;
#if !defined(XP_HOME_BAND_TEST) && !defined(XP_APP_TEST)
    case XP_SIMPLE_TRANSFER: {
      extern bool recordTransfer(ListBandPresentation&, const XpUiScene&, void*, const char*&);
      if (!operands || !recordTransfer(owner->frame, *scene, operands, owner->name)) return nullptr;
      return owner.release();
    }
#endif
    case XP_SIMPLE_NETWORK_MODES:
      owner->name = "Network modes";
#ifndef XP_HOME_BAND_TEST
      if (operands) {
        if (auto* rows = recordNetworkModes(owner->frame, *scene, operands)) {
          if (!owner->frame.collect(*resources, true) || !owner->frame.freezeResources(freezeNetworkModeRow, rows) ||
              !owner->frame.install())
            return nullptr;
          return owner.release();
        }
      }
#endif
      owner->headerId = XP_UI_NETWORK_HEADER;
      owner->title = tr(STR_FILE_TRANSFER);
      break;
    case XP_SIMPLE_QR:
#ifndef XP_HOME_BAND_TEST
      if (operands) QrPresentation::record(owner->frame, *scene, title, length, operands);
#endif
      owner->name = "QR";
      owner->headerId = 1000;
      owner->title = tr(STR_DISPLAY_QR);
      owner->qr = reinterpret_cast<const uint8_t*>(title);
      owner->qrLength = length;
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
    case XP_SIMPLE_MESSAGE:
      owner->name = "FullScreenMessage";
#ifndef XP_HOME_BAND_TEST
      if (!MessagePresentation::record(*owner, *scene, operands)) return nullptr;
#endif
      break;
    case XP_SIMPLE_PERCENT:
    case XP_SIMPLE_DIALOG:
      owner->name = "Dialog";
#ifndef XP_HOME_BAND_TEST
      if (operands && !DialogPresentation::record(*owner, *scene, *static_cast<const DialogFrame*>(operands),
                                                  screen == XP_SIMPLE_PERCENT))
        return nullptr;
#endif
      break;
    default:
      return nullptr;
  }
  if (!owner->prepare(screen) || !owner->frame.install()) return nullptr;
#ifndef XP_HOME_BAND_TEST
  if (screen == XP_SIMPLE_SETTINGS_ROOT && owner->frame.homeTitle) {
    auto& cut = *owner->frame.homeTitle;
    cut.resource = reinterpret_cast<uintptr_t>(owner->title);
    cut.generation = fontTableGeneration.load(std::memory_order_acquire);
    owner->frame.homeTitle = nullptr;
  }
  using Screen = ListBandPresentation::WindowScreen;
  if (screen == XP_SIMPLE_KEYBOARD && !owner->frame.listWindow(Screen::Keyboard)) return nullptr;
#endif
  return owner.release();
}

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
    extern void commitXtcChapters(XpChapterCuts&, const ListBandPresentation::Receipt&, unsigned, unsigned);
    auto* chapters = static_cast<XtcChapterBands*>(owner);
    commitXtcChapters(*chapters->cuts, chapters->receipt, chapters->bank, chapters->frame.bands());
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
  if (owner->headerId == XP_UI_BOOT_HEADER) {
    auto* startup = static_cast<StartupBands*>(owner);
    const auto source = startup->next.receipt.source;
    if (startup->slot) {
      new (startup->slot) CrashRecord(startup->next);
      renderer.publishPresentation(&startup->slot->receipt.source);
    }
    LOG_INF("FBF", "%s bands=%u", startup->slot ? "Crash" : "Boot", startup->frame.bands());
    delete startup;
    if (source.owner == &renderer) renderer.publishPresentation(source.owner, source.replay);
    return;
  }
  if (owner->headerId == XP_UI_WIFI_HEADER) {
    auto* wifi = static_cast<WifiBands*>(owner);
    wifi->frame.publishRecord();
    if (wifi->slot && renderer.presentationSource() == &wifi->next.receipt.source) {
      new (wifi->slot) WifiPresentation(wifi->next);
      renderer.publishPresentation(&wifi->slot->receipt.source);
    }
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
