#include "RustEpubResources.h"
#ifndef XP_APP_TEST
#include "components/StatusLayout.h"
#endif

#include <BidiUtils.h>
#include <BlePageTurner.h>
#include <BoardConfig.h>
#include <BookKey.h>
#include <BuildScratch.h>
#include <ContentProtection.h>
#include <Epub.h>
#include <Epub/Page.h>
#include <Epub/blocks/ImageBlock.h>
#include <Epub/converters/ImageToFramebufferDecoder.h>
#include <Epub/hyphenation/Hyphenator.h>
#include <FontCacheManager.h>
#include <GfxRenderer.h>

#include "RustReaderDocument.h"

// GfxRenderer.h selects the direct provider for firmware.
// Scalar metric callbacks below remain for XP_APP_TEST fixtures.
// Their stub renderer does not define XP_NATIVE_TEXT_MEASUREMENT.
#include <HalClock.h>
#include <HalDisplay.h>
#include <HalGPIO.h>
#include <HalMemory.h>
#include <HalPowerManager.h>
#include <HalStorage.h>
#include <InflateStream.h>
#ifdef XP_APP_TEST
#include <KOReaderDocumentId.h>
#endif
#include <Logging.h>
#include <Memory.h>
#include <ReaderProtection.h>
#ifdef XP_APP_TEST
#include <SdCardFont.h>
#endif
#include <SdCardFontSystem.h>
#include <TrustedTime.h>
#include <WiFi.h>

#include <algorithm>
#include <cstring>
#include <functional>
#include <memory>
#include <new>
#include <optional>
#include <string>
#include <string_view>
#include <vector>

#include "ClippingStore.h"
#include "CrossPointSettings.h"
#include "CrossPointState.h"
#include "DefinitionPayload.h"
#include "DictionaryUiBindings.h"
#include "EndOfBookOptions.h"
#include "KOReaderCredentialStore.h"
#include "MappedInputManager.h"
#include "ProgressMapper.h"
#include "ReaderFontSizes.h"
#include "ReaderUtils.h"
#ifdef XP_APP_TEST
#include "RustEpubPage.h"
#endif
#include "RustReaderDrawing.h"
#include "RustReaderLookup.h"
#include "SilentRestart.h"
#include "activities/ActivityManager.h"
#include "activities/OwnedLegacyActivity.h"
#include "activities/RenderLock.h"
#include "activities/settings/TextSettingsBands.h"
#include "components/HeaderBackTapTarget.h"
#include "components/ListBandPresentation.h"
#include "components/OptionPopup.h"
#include "components/ResidentImageFrame.h"
#include "components/RustInputSnapshot.h"
#include "components/UITheme.h"
#include "components/UiAppHelpers.h"
#include "components/icons/bookmark.h"
#include "fontIds.h"
#include "util/HomeButtonInput.h"
#include "util/PluginEvents.h"
#include "util/QrUtils.h"
#include "util/SlideSwitch.h"

const XpParaAllocator* paragraphAllocator();
const XpParaAllocator* paragraphPhysicalAllocator();

XpUiSelectionLayout selectionLayoutFacts(const GfxRenderer&, const MappedInputManager&);

namespace {
uint32_t physicalRenderQuery(const GfxRenderer& renderer, uint8_t query) {
  switch (query) {
    case XP_EPUB_RENDER_IS_BW:
      return renderer.getRenderMode() == GfxRenderer::BW;
    case XP_EPUB_RENDER_ASYNC_REFRESH:
      return renderer.supportsAsyncRefresh();
    case XP_EPUB_RENDER_USES_BAND_PATH:
      return display.usesBandPath();
    case XP_EPUB_RENDER_IS_X3:
      return gpio.deviceIsX3();
    case XP_EPUB_RENDER_IS_UC8279:
      return display.getController() == HalDisplay::Controller::UC8279 || BoardConfig::isPicco();
    case XP_EPUB_RENDER_ABSOLUTE_SUPPORTED:
      return renderer.grayscaleCapabilities(HalDisplay::GrayscaleMode::Absolute).supported();
    case XP_EPUB_RENDER_OVERLAY_CAPS:
    case XP_EPUB_RENDER_ABSOLUTE_CAPS: {
      const auto caps =
          renderer.grayscaleCapabilities(query == XP_EPUB_RENDER_ABSOLUTE_CAPS ? HalDisplay::GrayscaleMode::Absolute
                                                                               : HalDisplay::GrayscaleMode::Overlay);
      return (caps.stripUploads ? 1u : 0u) | (caps.base == HalDisplay::GrayscaleBase::Combined ? 2u : 0u) |
             (caps.asyncBase ? 4u : 0u);
    }
    case XP_EPUB_RENDER_STRIP_BOARD:
      return display.usesBandPath() || (BoardConfig::ACTIVE.board == BoardConfig::Board::XteinkX4 &&
                                        display.getController() == HalDisplay::Controller::SSD1677);
    case XP_EPUB_RENDER_WIDTH_BYTES:
      return renderer.getDisplayWidthBytes();
    case XP_EPUB_RENDER_HEIGHT:
      return renderer.getDisplayHeight();
    case XP_EPUB_RENDER_FREE_HEAP:
      return ESP.getFreeHeap();
    case XP_EPUB_RENDER_MAX_BLOCK:
      return ESP.getMaxAllocHeap();
    case XP_EPUB_RENDER_MODE:
      switch (renderer.getRenderMode()) {
        case GfxRenderer::BW:
          return 0;
        case GfxRenderer::GRAYSCALE_LSB:
          return 1;
        case GfxRenderer::GRAYSCALE_MSB:
          return 2;
      }
      break;
    case XP_EPUB_RENDER_INVERTED:
      return display.isInverted();
    case XP_EPUB_RENDER_WIDTH:
      return renderer.getDisplayWidth();
  }
  return 0;
}

uint32_t physicalRenderOperation(GfxRenderer& renderer, const XpEpubPhysicalOp& op) {
  const auto refresh = op.mode == XP_UI_HALF ? HalDisplay::HALF_REFRESH : HalDisplay::FAST_REFRESH;
  switch (op.kind) {
    case XP_EPUB_RENDER_CLEAR:
      renderer.clearScreen(op.value);
      break;
    case XP_EPUB_RENDER_DISPLAY:
      renderer.displayBuffer(refresh);
      break;
    case XP_EPUB_RENDER_DISPLAY_ASYNC:
      renderer.displayBufferAsync(refresh);
      break;
    case XP_EPUB_RENDER_GRAY_BASE:
      renderer.displayGrayscaleBase(refresh);
      break;
    case XP_EPUB_RENDER_ABSOLUTE_BASE:
      return renderer.displayGrayscaleBase(HalDisplay::GrayscaleMode::Absolute, refresh);
    case XP_EPUB_RENDER_PRECONDITION:
      renderer.preconditionGrayscale();
      break;
    case XP_EPUB_RENDER_MODE_SET:
      switch (op.mode) {
        case 0:
          renderer.setRenderMode(GfxRenderer::BW);
          break;
        case 1:
          renderer.setRenderMode(GfxRenderer::GRAYSCALE_LSB);
          break;
        case 2:
          renderer.setRenderMode(GfxRenderer::GRAYSCALE_MSB);
          break;
      }
      break;
    case XP_EPUB_RENDER_STRIP_BEGIN:
      renderer.beginStripTarget(op.buffer, op.y, op.rows);
      break;
    case XP_EPUB_RENDER_STRIP_END:
      renderer.endStripTarget();
      break;
    case XP_EPUB_RENDER_WAIT:
      renderer.waitRefreshComplete();
      break;
    case XP_EPUB_RENDER_WRITE_PLANE:
      renderer.writeGrayscalePlaneStrip(op.mode == 1, op.buffer, op.y, op.rows);
      break;
    case XP_EPUB_RENDER_GRAY_DISPLAY:
      renderer.displayGrayBuffer();
      break;
    case XP_EPUB_RENDER_CLEANUP:
#if FREEINK_UC8253_RESIDENT_ONLY && !defined(XP_APP_TEST)
      if (op.value == 0 && display.usesBandPath() && !display.isInverted() && !display.hasResidentBaseline()) {
        // A screenshot or popup may already have settled the toolbar's asynchronous refresh.
        const auto* source = renderer.displayedSource();
        if (source)
          source->withPresentationRows(
              [](void* context, PresentationRows& rows) {
                ResidentImageFrame frame(
                    *static_cast<GfxRenderer*>(context),
                    [](void* p, const XpGlyphTarget& target, uint8_t) {
                      return static_cast<PresentationRows*>(p)->paintRows(target.buffer, target.originY, target.rows);
                    },
                    &rows);
                if (frame.prepare(false, rows.redrawScratch) && frame.installPrepared())
                  display.cleanupGrayscaleBuffers(nullptr);
              },
              &renderer);
        break;
      }
#endif
      renderer.cleanupGrayscaleWithFrameBuffer();
      break;
    case XP_EPUB_RENDER_STORE_BW:
      return renderer.storeBwBuffer();
    case XP_EPUB_RENDER_RESTORE_BW:
      renderer.restoreBwBuffer();
      break;
    case XP_EPUB_RENDER_COPY_LSB:
      renderer.copyGrayscaleLsbBuffers();
      break;
    case XP_EPUB_RENDER_COPY_MSB:
      renderer.copyGrayscaleMsbBuffers();
      break;
    case XP_EPUB_RENDER_IDLE_A4:
#if FREEINK_DEVICE_EEGO_A4
      display.controllerIdle();
#endif
      break;
    case XP_EPUB_RENDER_READER_REFRESH:
      display.setReaderRefresh(op.value != 0);
      break;
    case XP_EPUB_RENDER_FULL_TONE:
#if FREEINK_DEVICE_EEGO_A4 || FREEINK_DEVICE_PICCO
      display.setOverlayFullTone(op.value != 0);
#endif
      break;
    case XP_EPUB_RENDER_COPY_STATUS:
#if defined(XP_STRIP_RENDER) && XP_STRIP_RENDER
      renderer.copyStatusToStrip(static_cast<int32_t>(op.value), op.mode != 0);
#endif
      break;
  }
  return 0;
}

void physicalImageWindow(uint8_t* bytes, uint32_t length) {
#if defined(XP_STRIP_RENDER) && XP_STRIP_RENDER
  ImageBlock::setRenderReadWindow(bytes, length);
#else
  (void)bytes;
  (void)length;
#endif
}
uint8_t physicalDisplaySource(XpDisplaySource* source) {
#if defined(XP_STRIP_RENDER) && XP_STRIP_RENDER
  return display.setFrameSource(source);
#elif FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  return display.setResidentTextSource(source);
#else
  (void)source;
  return 0;
#endif
}
uint8_t* physicalFramebuffer(const GfxRenderer& renderer, uint32_t* bytes) {
  *bytes = renderer.getBufferSize();
  return renderer.getFrameBuffer();
}
#ifdef XP_APP_TEST
uint8_t physicalPrewarmBegin(GfxRenderer& renderer, XpEpubFontScan* scan) {
  if (!renderer.getFontCacheManager()) return 0;
  scan->owner = renderer.getFontMap().raw();
  scan->active = 1;
  xp_font_frame_begin(static_cast<const XpLoadedFonts*>(scan->owner));
  return 1;
}
void physicalPrewarmFinish(XpEpubFontScan* scan) {
  if (scan->active) xp_font_frame_finish(static_cast<const XpLoadedFonts*>(scan->owner));
}
void physicalPrewarmDrop(XpEpubFontScan* scan) {
  if (!scan->active) return;
  const auto* owner = static_cast<const XpLoadedFonts*>(scan->owner);
  *scan = {};
  xp_font_frame_end(owner);
}
#endif

#ifdef XP_APP_TEST
static const GfxRenderer& sectionRenderer(void* raw) { return *static_cast<GfxRenderer*>(raw); }
[[maybe_unused]] int32_t textAdvance(void* context, int32_t font, XpParaSpan text, uint8_t style, int8_t tracking) {
  return sectionRenderer(context).getTextAdvanceX(font, text.len ? reinterpret_cast<const char*>(text.data) : "",
                                                  static_cast<EpdFontFamily::Style>(style), tracking);
}
void prepareText(void* context, int32_t font, const XpParaSpan* spans, uint32_t count, uint8_t space, uint8_t hyphen,
                 uint8_t styles, uint8_t small) {
  std::vector<const char*> segments;
  std::vector<size_t> lengths;
  segments.reserve(count);
  lengths.reserve(count);
  for (uint32_t i = 0; i < count; ++i) {
    segments.push_back(reinterpret_cast<const char*>(spans[i].data));
    lengths.push_back(spans[i].len);
  }
  sectionRenderer(context).ensureSdCardFontReady(font, segments.data(), lengths.data(), count, space, hyphen, styles,
                                                 small);
}
[[maybe_unused]] uint8_t startsRtl(XpParaSpan text, int32_t depth) {
  return BidiUtils::startsWithRtl(std::string_view(reinterpret_cast<const char*>(text.data), text.len), depth);
}
[[maybe_unused]] uint8_t visualOrder(XpParaSpan text, const uint16_t* offsets, uint32_t count, uint8_t rtl,
                                     uint16_t* order) {
  return BidiUtils::computeVisualWordOrder({reinterpret_cast<const char*>(text.data), text.len}, {offsets, count}, rtl,
                                           {order, count});
}
XpParaMetrics sectionMetrics{
    nullptr,
    nullptr,  // Layout tracing is installed only by the host instrumenter.
#ifdef XP_NATIVE_TEXT_MEASUREMENT
    nullptr,
    nullptr,
    nullptr,
    nullptr,
    nullptr,
    nullptr,
    prepareText,
    nullptr,
    nullptr,
#else
    textAdvance,
    [](void* c, int32_t f, uint8_t s) -> int32_t {
      return sectionRenderer(c).getSpaceWidth(f, static_cast<EpdFontFamily::Style>(s));
    },
    [](void* c, int32_t f, uint32_t a, uint32_t b, uint8_t s, int8_t t) -> int32_t {
      return sectionRenderer(c).getKerning(f, a, b, static_cast<EpdFontFamily::Style>(s), t);
    },
    [](void* c, int32_t f, uint32_t a, uint32_t b, uint8_t s) -> int32_t {
      return sectionRenderer(c).getSpaceAdvance(f, a, b, static_cast<EpdFontFamily::Style>(s));
    },
    [](void* c, int32_t f) -> int32_t { return sectionRenderer(c).getFontAscenderSize(f); },
    [](void* c, int32_t f) -> uint8_t { return sectionRenderer(c).isSdCardFont(f); },
    prepareText,
    startsRtl,
    visualOrder,
#endif
#ifdef XP_NATIVE_TEXT_MEASUREMENT
    [](const void* ctx) -> XpNativeProvider { return sectionRenderer(const_cast<void*>(ctx)).textProvider(); },
#else
    nullptr,
#endif
    nullptr};
#endif

// Persisted input settings consumed by the ordinary Rust reader.
static_assert(static_cast<uint32_t>(HomeButtonAction::Footnotes) == 4);
static_assert(static_cast<uint32_t>(HomeButtonAction::Sync) == 6);
static_assert(static_cast<uint32_t>(HomeButtonAction::Bookmark) == 7);
static_assert(static_cast<uint32_t>(HomeButtonAction::Dictionary) == 8);
static_assert(static_cast<uint32_t>(HomeButtonAction::ReaderMenu) == 9);
static_assert(static_cast<uint32_t>(HomeButtonAction::CreateClipping) == 11);
static_assert(static_cast<uint32_t>(HomeButtonAction::Ignore) == 1);
static_assert(static_cast<uint32_t>(CrossPointSettings::LP_MENU_KOSYNC) == 0);
static_assert(static_cast<uint32_t>(CrossPointSettings::LP_MENU_BOOKMARK) == 2);
static_assert(static_cast<uint32_t>(CrossPointSettings::LP_MENU_DICTIONARY) == 3);
static_assert(static_cast<uint32_t>(CrossPointSettings::LP_MENU_CREATE_CLIPPING) == 5);
static_assert(static_cast<uint32_t>(CrossPointSettings::LP_MENU_FOOTNOTES) == 6);
static_assert(static_cast<uint32_t>(CrossPointSettings::SHORT_PWRBTN::FOOTNOTES) == 4);
static_assert(static_cast<uint32_t>(CrossPointSettings::SHORT_PWRBTN::CREATE_CLIPPING) == 6);
// Cardinalities and toolbar setting consumed by Rust label/selection tables.
static_assert(CrossPointSettings::LINE_COMPRESSION_COUNT == 7);
static_assert(CrossPointSettings::PARAGRAPH_ALIGNMENT_COUNT == 5);
static_assert(CrossPointSettings::ORIENTATION_COUNT == 4);
static_assert(CrossPointSettings::FONT_FAMILY_COUNT == 1);
static_assert(CrossPointSettings::READER_MENU_TOOLBAR == 1);
// Raw mapped directions are translated to shared XpUiSwipe by ReaderUtils.
static_assert(static_cast<uint8_t>(MappedInputManager::SwipeDir::None) == 0);
static_assert(static_cast<uint8_t>(MappedInputManager::SwipeDir::Left) == 1);
static_assert(static_cast<uint8_t>(MappedInputManager::SwipeDir::Right) == 2);
static_assert(static_cast<uint8_t>(MappedInputManager::SwipeDir::Up) == 3);
static_assert(static_cast<uint8_t>(MappedInputManager::SwipeDir::Down) == 4);

XpAppText text(const std::string& value) { return {reinterpret_cast<const uint8_t*>(value.data()), value.size()}; }
XpAppText text(const char* value) { return {reinterpret_cast<const uint8_t*>(value), strlen(value)}; }
// C-string consumers borrow terminated owner storage; spans use owned() or view().
const char* pathText(XpAppText value) {
  if (!value.len) return "";
  assert(value.data && value.data[value.len] == 0);
  return reinterpret_cast<const char*>(value.data);
}
std::string owned(XpAppText value) {
  return value.len ? std::string(reinterpret_cast<const char*>(value.data), value.len) : std::string();
}

std::string_view view(XpAppText value) {
  return value.len ? std::string_view(reinterpret_cast<const char*>(value.data), value.len) : std::string_view();
}

const std::string& borrowed(XpAppNativeText value) {
  assert(value.native_string);
  const auto& result = *static_cast<const std::string*>(value.native_string);
  assert(result.size() == value.bytes.len && reinterpret_cast<const uint8_t*>(result.data()) == value.bytes.data);
  return result;
}

#ifdef XP_APP_TEST
// Retained native event formatting for injected host fixtures (HOST-RETIRE).
[[gnu::noinline]] void emitSession(XpAppText path, XpAppText document, const XpEpubSessionEvent* event) {
  char startTime[24], endTime[24], duration[16], startProgress[8], endProgress[8];
  snprintf(startTime, sizeof(startTime), "%lld", static_cast<long long>(event->start_time));
  snprintf(endTime, sizeof(endTime), "%lld", static_cast<long long>(event->end_time));
  snprintf(duration, sizeof(duration), "%lu", static_cast<unsigned long>(event->duration_seconds));
  snprintf(startProgress, sizeof(startProgress), "%u", event->start_progress);
  snprintf(endProgress, sizeof(endProgress), "%u", event->end_progress);
  const pluginevents::Var vars[] = {{"book", pathText(path)},         {"document", pathText(document)},
                                    {"start_time", startTime},        {"end_time", endTime},
                                    {"duration_seconds", duration},   {"start_progress_bp", startProgress},
                                    {"end_progress_bp", endProgress}, {"progress_scale", "10000"}};
  pluginevents::emit(pluginevents::Event::ReaderSession, vars, std::size(vars));
}

[[gnu::noinline]] void emitExit(XpAppText path, int32_t value) {
  char percent[8];
  snprintf(percent, sizeof(percent), "%d", static_cast<int>(value));
  const pluginevents::Var vars[] = {{"book", pathText(path)}, {"percent", percent}};
  pluginevents::emit(pluginevents::Event::ReaderExit, vars, std::size(vars));
}

#endif
MappedInputManager::Button inputButton(uint32_t index) {
  using Button = MappedInputManager::Button;
  constexpr Button buttons[] = {Button::Back, Button::Confirm, Button::Left, Button::Right,
                                Button::Up,   Button::Down,    Button::Power};
  assert(index < std::size(buttons));
  return buttons[index];
}

void readMargins(const GfxRenderer& renderer, int32_t* out) {
  int margins[4]{};
  renderer.getOrientedViewableTRBL(&margins[0], &margins[1], &margins[2], &margins[3]);
  for (size_t i = 0; i < std::size(margins); ++i) out[i] = margins[i];
#ifndef XP_APP_TEST
  if (BoardConfig::ACTIVE.statusBarOffsetY && SETTINGS.statusBarSpec().textLaneVisible(true)) {
    out[2] -= UITheme::getStatusBarOffsetY(renderer);
  }
#endif
}

}  // namespace

extern GfxRenderer renderer;
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3 && !XP_STRIP_RENDER && !defined(XP_APP_TEST)
#include <xp_ffi.h>

#include "ReaderSleepPage.h"
#include "activities/util/ViewerBands.h"
#include "components/ReaderActionPresentation.h"
#include "components/ResidentImageFrame.h"
#include "components/SleepListSource.h"
extern "C" {
bool xp_epub_page_actions(void* owner, ReaderActionLabels*, bool publish);
bool xp_epub_toolbar_font_identity(void*, const XpUiScene*, const int32_t*, size_t, uint32_t*);
bool xp_epub_toolbar_visit_title(void* owner, void* context, bool (*visit)(void*, const char*));
uint8_t* xp_epub_toolbar_spare(void* drawing, size_t* bytes, const void** labels);
const char* xp_epub_toolbar_text(const void* labels, uint32_t handle);
const OptionPopup* xp_epub_toolbar_popup(void* owner);
struct XpFrozenEpubPage;
uint32_t xp_epub_toolbar_image_state(const XpFrozenEpubPage*);
XpFrozenEpubPage* xp_epub_freeze_page(void* owner, bool* lostPartial);
void xp_epub_retain_page(const XpFrozenEpubPage*);
bool xp_epub_frozen_rows(const XpFrozenEpubPage*, uint8_t* dest, uint16_t first, uint16_t count);
void xp_epub_release_page(XpFrozenEpubPage*);
struct XpSavedPage;
XpSavedPage* xp_epub_page_operands(void* owner);
XpFrozenEpubPage* xp_epub_page_reopen(const XpSavedPage*);
void xp_epub_page_operands_release(XpSavedPage*);
}

namespace {
struct ReleaseFrozenPage {
  void operator()(XpFrozenEpubPage* page) const { xp_epub_release_page(page); }
};
using FrozenPageOwner = std::unique_ptr<XpFrozenEpubPage, ReleaseFrozenPage>;

class OpenReaderPage;
}  // namespace

// The render lock protects reader lifetime and the illustration receipt. Serial releases its node outside that lock.
class ReaderPageRegistry {
 public:
  struct Images {
    void* reader;
    uint32_t* values = nullptr;
    uint32_t count = 0;
    uint32_t layout = 0;
    uint8_t committedPeer[32]{};
  } images;
  OpenReaderPage* first = nullptr;
  FrozenPageOwner sleep;
  bool sleeping = false;

  explicit ReaderPageRegistry(void* reader) : images{reader} {}
  static ReaderPageRegistry*& current() { return renderer.readerPageRegistry; }
  static bool ensure(void* owner) {
    if (!current()) current() = new (std::nothrow) ReaderPageRegistry(owner);
    return current() && current()->images.reader == owner;
  }
  void rememberSleepPage(XpFrozenEpubPage* page) {
    if (!sleeping || sleep || !page) return;
    xp_epub_retain_page(page);
    sleep.reset(page);
  }
};

#if UINTPTR_MAX == UINT32_MAX
static_assert(sizeof(ReaderPageRegistry) == 60);
#endif

extern "C" ReaderPageRegistry::Images* xp_native_reader_images() {
  auto* registry = ReaderPageRegistry::current();
  return registry ? &registry->images : nullptr;
}

namespace {
class OpenReaderPage {
  static inline portMUX_TYPE mutex = portMUX_INITIALIZER_UNLOCKED;
  OpenReaderPage* next = nullptr;
  XpFrozenEpubPage* page = nullptr;

 public:
  OpenReaderPage() = default;
  OpenReaderPage(const OpenReaderPage&) = delete;
  OpenReaderPage& operator=(const OpenReaderPage&) = delete;
  ~OpenReaderPage() {
    portENTER_CRITICAL(&mutex);
    if (page) {
      auto** link = &ReaderPageRegistry::current()->first;
      while (*link != this) link = &(*link)->next;
      *link = next;
    }
    portEXIT_CRITICAL(&mutex);
  }

  void record(void* owner, XpFrozenEpubPage* held) {
    auto* registry = ReaderPageRegistry::current();
    if (!registry || registry->images.reader != owner || !held) return;
    portENTER_CRITICAL(&mutex);
    next = registry->first;
    registry->first = this;
    page = held;
    portEXIT_CRITICAL(&mutex);
  }

  static XpFrozenEpubPage* borrow(const void* owner) {
    auto* registry = ReaderPageRegistry::current();
    if (!registry || (owner && registry->images.reader != owner)) return nullptr;
    portENTER_CRITICAL(&mutex);
    auto* result = registry->sleep ? registry->sleep.get() : registry->first ? registry->first->page : nullptr;
    if (result) xp_epub_retain_page(result);
    portEXIT_CRITICAL(&mutex);
    return result;
  }

  static void forget(const void* owner, bool exiting) {
    auto* registry = ReaderPageRegistry::current();
    if (!registry || registry->images.reader != owner) return;
    portENTER_CRITICAL(&mutex);
    while (auto* item = registry->first) {
      registry->first = item->next;
      item->page = nullptr;
    }
    if (exiting) ReaderPageRegistry::current() = nullptr;
    portEXIT_CRITICAL(&mutex);
    if (exiting) {
      assert(!registry->images.values);
      delete registry;
    }
  }
};

struct EpubPageRows {
  FrozenPageOwner page;
  OpenReaderPage open;
  std::unique_ptr<uint8_t[]> strip;

  static const uint8_t* band(void* ctx, int first, int count) {
    auto& self = *static_cast<EpubPageRows*>(ctx);
    if (!xp_epub_frozen_rows(self.page.get(), self.strip.get(), first, count)) abort();
    return self.strip.get();
  }

  static bool prepareStrip(void* raw) {
    auto& strip = static_cast<EpubPageRows*>(raw)->strip;
    if (!strip) strip = makeUniqueNoThrow<uint8_t[]>(residentpanel::stride() * DetachedRows::bandHeight);
    return strip != nullptr;
  }

  struct Repeated {
    std::unique_ptr<XpSavedPage, decltype(&xp_epub_page_operands_release)> operands{nullptr,
                                                                                    xp_epub_page_operands_release};
    std::unique_ptr<EpubPageRows> pixels;
    GfxRenderer::Orientation orientation;

    static bool prepare(void* p) {
      auto& saved = *static_cast<Repeated*>(p);
      if (saved.pixels) return true;
      auto rows = makeUniqueNoThrow<EpubPageRows>();
      if (!rows) return false;
      const auto previous = renderer.getOrientation();
      renderer.setOrientation(saved.orientation);
      rows->page.reset(xp_epub_page_reopen(saved.operands.get()));
      renderer.setOrientation(previous);
      if (!rows->page) return false;
      rows->strip = makeUniqueNoThrow<uint8_t[]>(residentpanel::stride() * DetachedRows::bandHeight);
      if (!rows->strip) return false;
      saved.pixels = std::move(rows);
      return true;
    }
  };

  static bool replay(void* owner, PresentationSource::Use use, void* context, DetachedRows* detached, bool repeat) {
    ReaderActionLabels labels;
    if (!xp_epub_page_actions(owner, &labels, false)) return false;
    auto remember = [](void* owner, const ReaderActionLabels& next) {
      auto value = next;
      return xp_epub_page_actions(owner, &value, true);
    };
    return ReaderActionPresentation::replay(renderer, {owner, replay}, replayPage, labels, remember, use, context,
                                            detached, repeat);
  }

  static bool replayPage(void* owner, PresentationSource::Use use, void* context, DetachedRows* detached, bool repeat) {
    return preparePage(owner, use, context, detached, repeat, nullptr);
  }

  static bool preparePage(void* owner, PresentationSource::Use use, void* context, DetachedRows* detached, bool repeat,
                          uint32_t* imageState) {
    FrozenPageOwner page(OpenReaderPage::borrow(owner));
    const bool shared = page != nullptr;
    if (!page) {
      bool lostPartial = false;
      page.reset(xp_epub_freeze_page(owner, &lostPartial));
      if (!page) {
        return !imageState && lostPartial && ResidentImageFrame::replayWhite(nullptr, use, context, detached, repeat);
      }
    }
    if (imageState) *imageState = xp_epub_toolbar_image_state(page.get());
    auto* registry = ReaderPageRegistry::current();
    if (registry) registry->rememberSleepPage(page.get());
    if (detached) {
      auto rows = makeUniqueNoThrow<EpubPageRows>();
      if (!rows) return false;
      rows->page = std::move(page);
      rows->open.record(owner, rows->page.get());
      if (!prepareStrip(rows.get())) return false;
      static constexpr DetachedRows::Operations ops{band, [](void* p) { delete static_cast<EpubPageRows*>(p); }};
      if (repeat && (shared || (registry && registry->images.count > 1))) {
        static constexpr DetachedRows::Operations sharedOps{
            band, ops.release, prepareStrip, [](void* p) { static_cast<EpubPageRows*>(p)->strip.reset(); }};
        detached->adopt(rows.release(), sharedOps);
        return true;
      }
      if (repeat) {
        auto saved = makeUniqueNoThrow<Repeated>();
        if (saved) saved->operands.reset(xp_epub_page_operands(owner));
        if (saved && saved->operands) {
          saved->orientation = renderer.getOrientation();
          saved->pixels = std::move(rows);
          static constexpr DetachedRows::Operations repeated{
              [](void* p, int first, int count) { return band(static_cast<Repeated*>(p)->pixels.get(), first, count); },
              [](void* p) { delete static_cast<Repeated*>(p); }, Repeated::prepare,
              [](void* p) { static_cast<Repeated*>(p)->pixels.reset(); }};
          detached->adopt(saved.release(), repeated);
          return true;
        }
      }
      detached->adopt(rows.release(), ops);
      return true;
    }
    OpenReaderPage open;
    open.record(owner, page.get());
    PresentationRows rows{page.get(), [](void* p, uint8_t* dst, int first, int count) {
                            return xp_epub_frozen_rows(static_cast<XpFrozenEpubPage*>(p), dst, first, count);
                          }};
    use(context, rows);
    return true;
  }
};

struct PendingToolbarPage {
  const void* reader;
  const XpFrozenEpubPage* page;
  uint8_t orientation;
};
bool matchesPendingToolbarPage(const PendingToolbarPage& candidate);

bool borrowPendingToolbar(const PresentationSource&, PresentationSource::Use, void*);

struct ToolbarPlan {
  struct Drop {
    void operator()(XpUiPlan* plan) const { xp_ui_plan_drop(plan); }
  };
  std::unique_ptr<XpUiPlan, Drop> plan;
  bool record(const XpUiScene& scene, const XpUiRecorder& resources, const ReaderActionLabels* actions,
              const OptionPopup* dialog, int selection, size_t available) {
    const auto* fonts = renderer.getFontMap().raw();
    UiPlanMetrics metrics(fonts);
    metrics.measureSpace(UI_12_FONT_ID);
    for (unsigned attempt = 0; attempt < 2; ++attempt) {
      plan.reset();
      plan.reset(xp_ui_plan_create(residentpanel::width(), residentpanel::height(), available));
      if (!plan) return false;
      if (!(attempt ? xp_font_screen_pin_resident(fonts) : xp_font_screen_scan_pixels(fonts))) return false;
      const auto generation = fontTableGeneration.load(std::memory_order_acquire);
      if (actions && actions->messages[0]) {
        GfxRenderer::RecordScope record(renderer, *plan);
        for (unsigned i = 0; i < 2 && actions->messages[i]; ++i) {
          const auto bounds = BaseTheme::popupBounds(renderer, actions->messages[i]);
          BaseTheme::paintPopup(renderer, actions->messages[i], bounds);
          if (actions->progress[i] != ReaderActionLabels::noProgress)
            BaseTheme::paintPopupProgress(renderer, bounds, actions->progress[i]);
        }
      }
      bool ready;
      {
        GfxRenderer::RecordScope record(renderer, *plan, &resources);
        ready = renderer.drawUiScene(scene);
      }
      if (dialog) {
        GfxRenderer::RecordScope record(renderer, *plan);
        dialog->paintFrozenDialog(renderer, selection);
      }
      if (!attempt) {
        const bool stable = generation == fontTableGeneration.load(std::memory_order_acquire);
        const auto pixels = xp_font_screen_load_pixels(fonts, XP_PIXELS_ONLY, ready && stable ? plan.get() : nullptr);
        if (pixels == XP_FONT_SCREEN_BOUND || pixels == XP_FONT_SCREEN_DEGRADED) {
          if (pixels == XP_FONT_SCREEN_DEGRADED)
            LOG_ERR("FBF", "Toolbar used built-in glyphs for unavailable SD characters");
          return xp_ui_plan_ready(plan.get());
        }
        if (pixels == XP_FONT_SCREEN_RELOADED) continue;
        if (pixels != XP_FONT_SCREEN_RESIDENT) return false;
      } else if (!xp_font_screen_end(fonts)) {
        return false;
      }
      return ready && xp_ui_plan_ready(plan.get()) && generation == fontTableGeneration.load(std::memory_order_acquire);
    }
    return false;
  }
};

// The command arena belongs to the open toolbar. It is invalidated before a new draw or teardown.
struct ToolbarPresentation {
  ListBandPresentation::Receipt receipt;
  void* reader;
  const XpUiCommand* commands;
  const OptionPopup* dialog;
  int16_t selection;
  struct Label {
    uint32_t handle;
    const char* text;
  };
  uint16_t labelCount;

  static ToolbarPresentation* describeScene(void* owner, const XpUiScene& scene, const XpUiPaint& paint,
                                            const OptionPopup* dialog) {
    size_t bytes = 0;
    const void* labels = nullptr;
    uint8_t* spare = xp_epub_toolbar_spare(paint.context, &bytes, &labels);
    if (bytes < sizeof(ToolbarPresentation) || scene.command_count > INT16_MAX) return nullptr;
    static_assert(alignof(ToolbarPresentation) <= alignof(XpUiCommand));
    auto* item = new (spare) ToolbarPresentation{};
    auto* end = spare + bytes;
    auto* entries = reinterpret_cast<Label*>(item + 1);
    for (unsigned i = 0; i < scene.command_count; ++i) {
      const auto& c = scene.commands[i];
      if (c.kind != XP_UI_TEXT_HANDLE) continue;
      const auto* value = xp_epub_toolbar_text(labels, c.resource);
      if (!value) return nullptr;
      auto* entry = entries + item->labelCount;
      if (static_cast<size_t>(end - reinterpret_cast<uint8_t*>(entry)) < sizeof(Label)) return nullptr;
      // Row and pagination strings live with the command arena. The title and progress borrow render inputs.
      if (c.resource == XP_UI_READER_TITLE || c.resource == XP_UI_READER_PROGRESS ||
          c.resource == XP_UI_READER_HEADER) {
        const size_t len = strlen(value) + 1;
        if (static_cast<size_t>(end - reinterpret_cast<uint8_t*>(entry + 1)) < len) return nullptr;
        end -= len;
        memcpy(end, value, len);
        value = reinterpret_cast<const char*>(end);
      }
      new (entry) Label{c.resource, value};
      ++item->labelCount;
    }
    item->reader = owner;
    item->commands = scene.commands;
    item->dialog = dialog;
    item->selection = dialog ? dialog->currentSelection() : 0;
    item->receipt.commands = scene.command_count;
    item->receipt.source = {item, replay};
    return item;
  }

  static bool describe(void* p, const XpUiCommand& command, SleepListLeaf& leaf) {
    const auto& item = *static_cast<ToolbarPresentation*>(p);
    if (command.kind == XP_UI_BITMAP) {
      if (command.resource < XP_UI_READER_TOOL_CONTENTS || command.resource > XP_UI_READER_TOOL_NEXT) return false;
      leaf.kind = SleepListLeaf::Kind::Custom;
      leaf.iconId = command.resource - XP_UI_READER_TOOL_CONTENTS;
      leaf.custom = [](GfxRenderer& renderer, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip,
                       const SleepListLeaf& icon) {
        auto copy = c;
        copy.resource = XP_UI_READER_TOOL_CONTENTS + icon.iconId;
        return frame.stamp(
            [](void* p, const XpGlyphTarget*, const XpUiCommand* icon, XpUiRect clip) {
              drawReaderToolbarIcon(*static_cast<GfxRenderer*>(p), icon->resource, icon->rect, clip);
            },
            &renderer, copy, clip);
      };
      return true;
    }
    const auto* labels = reinterpret_cast<const Label*>(&item + 1);
    for (unsigned i = 0; i < item.labelCount; ++i) {
      if (labels[i].handle == command.resource) {
        leaf.labels[0] = labels[i].text;
        return true;
      }
    }
    return false;
  }

  static bool replay(void* p, PresentationSource::Use use, void* context, DetachedRows* detached, bool repeat) {
    auto& self = *static_cast<ToolbarPresentation*>(p);
    if (self.dialog && xp_epub_toolbar_popup(self.reader) != self.dialog) return false;
    if (use && !detached && borrowPendingToolbar(self.receipt.source, use, context)) return true;
    DetachedRows page, scene;
    if (!EpubPageRows::replay(self.reader, nullptr, nullptr, &page, repeat)) return false;
    if (!captureSleepList(renderer, self.commands, self.receipt.commands, self.receipt, p, describe, scene, &page,
                          self.dialog, self.selection))
      return false;
    PresentationSource::deliver(scene, use, context, detached);
    return true;
  }
};

// Toolbar scenes have one resource generation and no inline string offsets.
// Store label pointers in place of handles once the live bindings have unwound.
struct ToolbarReceipt {
  struct Command {
    XpUiRect rect;
    union {
      uint32_t resource;
      const char* label;
    };
    int32_t font;
    uint8_t kind, paint, radius, width, style, align, maxLines, corners;

    XpUiCommand expand(uint32_t index) const {
      return {rect,     kind == XP_UI_TEXT_HANDLE ? index : resource,
              1,        font,
              0,        0,
              kind,     paint,
              radius,   width,
              style,    align,
              maxLines, corners};
    }
  };
  static_assert(sizeof(Command) == 24);
  PresentationSource source;
  void* reader;
  const OptionPopup* dialog;
  const Command* commands;
  uint32_t titleCrc;
  uint32_t sourceIdentity;
  int16_t selection;
  uint16_t count;
  uint8_t orientation;
  bool reopenTitle;

  static bool fonts(void* reader, const XpUiScene& scene, const ReaderActionLabels* actions, const OptionPopup* dialog,
                    uint32_t& identity) {
    int32_t extra[2];
    size_t count = 0;
    if (actions && actions->messages[0]) extra[count++] = UI_12_FONT_ID;
    if (dialog) extra[count++] = uiScaleSpec().bodyFontId;
    return xp_epub_toolbar_font_identity(reader, &scene, extra, count, &identity);
  }

  // The Rust caller lends a writable command arena through this callback. After capture only the hit table is used.
  static ToolbarReceipt* save(void* reader, const XpUiScene& scene, const XpUiPaint& paint,
                              const ReaderActionLabels* actions, const OptionPopup* dialog, uint32_t imageState) {
    uint32_t identity;
    if (!fonts(reader, scene, actions, dialog, identity)) return nullptr;
    size_t spareSize;
    const void* bindings;
    auto* spare = xp_epub_toolbar_spare(paint.context, &spareSize, &bindings);
    auto* end = spare + spareSize;
    auto* base = reinterpret_cast<uint8_t*>(const_cast<XpUiCommand*>(scene.commands));
    const size_t records = scene.command_count * sizeof(Command);
    if (static_cast<size_t>(end - base) < records + sizeof(ToolbarReceipt)) return nullptr;
    auto* entries = reinterpret_cast<Command*>(base);
    auto* storage = base + records;
    auto* strings = storage + sizeof(ToolbarReceipt);
    uint32_t titleCrc = 0;
    bool reopen = false;
    Command* chapter = nullptr;
    Command* progress = nullptr;
    Command* indicator = nullptr;
    for (unsigned i = 0; i < scene.command_count; ++i) {
      const auto c = scene.commands[i];
      auto* entry = new (entries + i) Command{c.rect,  {c.resource}, c.font,  c.kind,      c.paint,  c.radius,
                                              c.width, c.style,      c.align, c.max_lines, c.corners};
      if (c.kind != XP_UI_TEXT_HANDLE) continue;
      entry->label = xp_epub_toolbar_text(bindings, c.resource);
      if (!entry->label) return nullptr;
      if (c.resource == XP_UI_READER_TITLE) chapter = entry;
      if (c.resource == XP_UI_READER_PROGRESS) progress = entry;
      if (c.resource == XP_UI_READER_PANEL_PAGE) indicator = entry;
    }
    // The row labels and translated panel title belong to the toolbar or flash.
    // Copy transient strings only after consuming every original command.
    auto copy = [&](Command& c) {
      const size_t length = strlen(c.label) + 1;
      if (length > static_cast<size_t>(end - strings)) return false;
      memcpy(strings, c.label, length);
      c.label = reinterpret_cast<const char*>(strings);
      strings += length;
      return true;
    };
    if ((progress && !copy(*progress)) || (indicator && !copy(*indicator))) return nullptr;
    if (chapter && !copy(*chapter)) {
      reopen = true;
      titleCrc = xp_crc32(reinterpret_cast<const uint8_t*>(chapter->label), strlen(chapter->label));
      chapter->label = nullptr;
    }
    auto* item = new (storage) ToolbarReceipt{};
    item->source = {item, replay};
    item->reader = reader;
    item->commands = entries;
    item->count = scene.command_count;
    item->dialog = dialog;
    item->selection = dialog ? dialog->currentSelection() : 0;
    item->orientation = renderer.getOrientation();
    item->sourceIdentity = identity ^ imageState;
    item->reopenTitle = reopen;
    item->titleCrc = titleCrc;
    return item;
  }

  bool recordPlan(ToolbarPlan& plan, const ReaderActionLabels* actions, size_t budget, uint32_t imageState) {
    const size_t expandedBytes = count * sizeof(XpUiCommand) + 8;
    if (expandedBytes >= budget) return false;
    auto expanded = makeUniqueNoThrow<XpUiCommand[]>(count);
    if (!expanded) return false;
    for (unsigned i = 0; i < count; ++i) expanded[i] = commands[i].expand(i + 1);
    struct Replay {
      const ToolbarReceipt& receipt;
      const XpUiCommand* commands;
      ToolbarPlan& plan;
      const ReaderActionLabels* actions;
      size_t budget;
      const char* title;
      uint32_t imageState;
      static bool record(void* ctx, const char* title) {
        auto& r = *static_cast<Replay*>(ctx);
        if (r.receipt.reopenTitle &&
            (!title || xp_crc32(reinterpret_cast<const uint8_t*>(title), strlen(title)) != r.receipt.titleCrc))
          return false;
        r.title = title;
        const XpUiRecorder resources{
            &r, [](void*, uint32_t, uint32_t generation) { return generation == 1; },
            [](void* p, XpUiPlan*, const XpUiCommand* c, XpUiRect clip, const uint8_t*, size_t) {
              auto& r = *static_cast<Replay*>(p);
              if (c->kind == XP_UI_BITMAP) {
                if (c->resource < XP_UI_READER_TOOL_CONTENTS || c->resource > XP_UI_READER_TOOL_NEXT) return false;
                drawReaderToolbarIcon(renderer, c->resource, c->rect, clip);
                return true;
              }
              if (c->kind != XP_UI_TEXT_HANDLE || !c->resource || c->resource > r.receipt.count) return false;
              const auto* value = r.receipt.commands[c->resource - 1].label;
              renderer.drawUiText(*c, clip, value ? value : r.title);
              return true;
            }};
        const XpUiScene scene{r.commands, nullptr, nullptr, 1, r.receipt.count, 0, 0, XP_UI_NONE, 0};
        uint32_t identity;
        return fonts(r.receipt.reader, scene, r.actions, r.receipt.dialog, identity) &&
               (identity ^ r.imageState) == r.receipt.sourceIdentity &&
               r.plan.record(scene, resources, r.actions, r.receipt.dialog, r.receipt.selection, r.budget);
      }
    } replay{*this, expanded.get(), plan, actions, budget - expandedBytes, nullptr, imageState};
    return reopenTitle ? xp_epub_toolbar_visit_title(reader, &replay, Replay::record)
                       : Replay::record(&replay, nullptr);
  }

  struct Detached {
    ToolbarPlan overlay;
    DetachedRows page;
    XpGlyphTarget target;
    static const uint8_t* band(void* owner, int first, int rows) {
      auto& self = *static_cast<Detached*>(owner);
      // replayPage gives this operation an exclusive producer strip.
      auto t = self.target;
      t.buffer = const_cast<uint8_t*>(self.page.band(first, rows));
      t.bufferLen = rows * t.stride;
      t.originY = first;
      t.rows = rows;
      t.strip = 1;
      return t.buffer && xp_ui_plan_replay(self.overlay.plan.get(), &t) ? t.buffer : nullptr;
    }
  };

  bool directRows(PresentationSource::Use use, void* context, DetachedRows* detached, bool repeat) {
    auto out = makeUniqueNoThrow<Detached>();
    if (!out) return false;
    XpPageTarget pageTarget{};
    renderer.pageTarget(pageTarget, false);
    out->target = pageTarget.glyphs;
    const auto& t = out->target;
    if (t.width != residentpanel::width() || t.height != residentpanel::height() ||
        t.stride != residentpanel::stride() || t.strip || t.scanning || t.plane != GfxRenderer::BW)
      return false;
    ReaderActionLabels actions;
    uint32_t imageState;
    if (!xp_epub_page_actions(reader, &actions, false) ||
        !EpubPageRows::preparePage(reader, nullptr, nullptr, &out->page, repeat, &imageState) || !out->page.prepare() ||
        !recordPlan(out->overlay, &actions, 24 * 1024 - sizeof(Detached) - 8, imageState))
      return false;
    static constexpr DetachedRows::Operations ops{
        Detached::band,
        [](void* p) { delete static_cast<Detached*>(p); },
        [](void* p) { return static_cast<Detached*>(p)->page.prepare(); },
        [](void* p) { static_cast<Detached*>(p)->page.releasePixels(); },
        nullptr,
        [](void* p) { return xp_ui_plan_bytes(static_cast<Detached*>(p)->overlay.plan.get()); },
        true};
    static constexpr DetachedRows::Operations once{ops.band, ops.release,   nullptr, nullptr,
                                                   nullptr,  ops.planBytes, true};
    DetachedRows result;
    const bool canRepeat = out->page.canReleasePixels();
    result.adopt(out.release(), canRepeat ? ops : once);
    PresentationSource::deliver(result, use, context, detached);
    return true;
  }

  static bool replay(void* p, PresentationSource::Use use, void* context, DetachedRows* detached, bool repeat) {
    auto& receipt = *static_cast<ToolbarReceipt*>(p);
    if (use && !detached && borrowPendingToolbar(receipt.source, use, context)) return true;
    if (receipt.orientation != renderer.getOrientation() ||
        (receipt.dialog && xp_epub_toolbar_popup(receipt.reader) != receipt.dialog))
      return false;
    return receipt.directRows(use, context, detached, repeat);
  }
};

static_assert(sizeof(ToolbarReceipt) == 36);
}  // namespace

bool captureRestoredPercentPage(const void* reader, DetachedRows& rows, bool repeat) {
  return EpubPageRows::replay(const_cast<void*>(reader), nullptr, nullptr, &rows, repeat);
}

namespace {
struct XtcSource {
  ReaderActionLabels actions;
  PresentationSource::Replay bare;

  static bool replay(void* owner, PresentationSource::Use use, void* context, DetachedRows* detached, bool repeat) {
    auto& source = *static_cast<XtcSource*>(owner);
    auto remember = [](void* raw, const ReaderActionLabels& labels) {
      static_cast<XtcSource*>(raw)->actions = labels;
      return true;
    };
    return ReaderActionPresentation::replay(renderer, {owner, replay}, source.bare, source.actions, remember, use,
                                            context, detached, repeat);
  }
};
}  // namespace

extern "C" bool xp_native_reader_source(void* owner, uint8_t operation) {
  if (operation >= 6 && operation <= 9) return viewer::source(owner, operation);
  switch (operation) {
    case 0:
      OpenReaderPage::forget(owner, true);
      renderer.forgetDirectPresentation(owner);
      return true;
    case 1:
      OpenReaderPage::forget(owner, false);
      renderer.publishPresentation(owner, EpubPageRows::replay);
      return true;
    case 3:
      return ReaderPageRegistry::ensure(owner);
    case 4:
      return matchesPendingToolbarPage(*static_cast<const PendingToolbarPage*>(owner));
    case 5: {
      struct ToolbarReceiptQuery {
        const void* reader;
        const PresentationSource* receipt;
      };
      auto& query = *static_cast<ToolbarReceiptQuery*>(owner);
      const auto* source = renderer.presentationSource();
      if (display.getController() != HalDisplay::Controller::UC8253 || !source ||
          source->replay != ToolbarReceipt::replay ||
          static_cast<ToolbarReceipt*>(source->owner)->reader != query.reader)
        return false;
      query.receipt = source;
      return true;
    }
    case 10: {
      // Only the synchronous transfer borrows the frame and raster callback.
      struct Image {
        void* context;
        ResidentImageFrame::Paint paint;
        void (*transfer)(void*, void*, void (*)(void*, uint8_t));
      };
      auto& image = *static_cast<Image*>(owner);
      ResidentImageFrame frame(renderer, image.paint, image.context);
      if (!frame.install(display.isInverted())) {
        LOG_DBG("XTR", "Band refusal: source-install");
        return false;
      }
      image.transfer(image.context, &frame, [](void* p, uint8_t pass) {
        auto& source = *static_cast<ResidentImageFrame*>(p);
        if (pass == UINT8_MAX)
          source.repaintFirstBand();
        else
          source.setPass(pass);
      });
      return true;
    }
    case 11:
      renderer.publishPresentation(owner, XtcSource::replay);
      return true;
    case 12: {
      struct Raster {
        void* context;
        bool (*paint)(void*, const XpGlyphTarget&);
        PresentationSource::Use use;
        void* data;
      };
      auto& raster = *static_cast<Raster*>(owner);
      auto frame = makeUniqueNoThrow<ListBandPresentation>(renderer, XpUiScene{});
      if (!frame || !frame->prepareRaster(raster.paint, raster.context, nullptr)) return false;
      // A bare raster has no list receipt. As in deliver(), it can only supply
      // rows. ReaderActionPresentation handles overlays on the caller's side.
      PresentationRows rows{frame.get(),
                            [](void* p, uint8_t* dst, int first, int count) {
                              return static_cast<ListBandPresentation*>(p)->paintRows(dst, first, count);
                            },
                            [](void*, const PopupRequest&) { return false; }};
      raster.use(raster.data, rows);
      return true;
    }
    case 13: {
      struct Adopt {
        DetachedRows* out;
        void* context;
        const DetachedRows::Operations* operations;
      };
      auto& rows = *static_cast<Adopt*>(owner);
      rows.out->adopt(rows.context, *rows.operations);
      return rows.out->allowChangedSource;
    }
    case 14:
      renderer.forgetDirectPresentation(owner);
      return true;
    default:
      const auto* source = renderer.presentationSource();
      return source && source->owner == owner && source->replay == EpubPageRows::replay;
  }
}

namespace {
bool prepareToolbarLayers(ListBandPresentation& frame, XpFrozenEpubPage* page, const XpUiPaint& paint,
                          const ReaderActionLabels* labels) {
  auto paintPage = [](void* p, const XpGlyphTarget& band) {
    return xp_epub_frozen_rows(static_cast<XpFrozenEpubPage*>(p), band.buffer, band.originY, band.rows);
  };
  if (labels) {
    auto background = makeUniqueNoThrow<ListBandPresentation>(renderer, XpUiScene{});
    if (!background || !background->prepareRaster(paintPage, page, nullptr) ||
        !ReaderActionPresentation::prepare(*background, *labels))
      return false;
    if (!frame.prepareOverlay(
            [](void* p, const XpGlyphTarget& band) {
              return static_cast<ListBandPresentation*>(p)->paintRows(band.buffer, band.originY, band.rows);
            },
            background.release(), paint, [](void* p) { delete static_cast<ListBandPresentation*>(p); }))
      return false;
  } else if (!frame.prepareOverlay(paintPage, page, paint)) {
    return false;
  }
  return true;
}

struct ToolbarUpdate : ListBandPresentation, HalDisplay::DeferredBaseline {
  FrozenPageOwner page;
  OpenReaderPage open;
  bool deferred;
  unsigned references = 1;
  const PresentationSource* presentation = nullptr;
  static ToolbarUpdate* pending() {
    auto* baseline = display.pendingResidentBaseline();
    return baseline && baseline->release == release ? static_cast<ToolbarUpdate*>(baseline) : nullptr;
  }

  ToolbarUpdate(const XpUiScene& scene, bool deferred)
      : ListBandPresentation(::renderer, scene), DeferredBaseline{release}, deferred(deferred) {}

  void drop() {
    if (--references == 0) delete this;
  }
  static void release(DeferredBaseline* owner) {
    auto* update = static_cast<ToolbarUpdate*>(owner);
    update->drop();
  }
};

bool matchesPendingToolbarPage(const PendingToolbarPage& candidate) {
  auto* update = ToolbarUpdate::pending();
  if (!update || update->page.get() != candidate.page || !update->presentation ||
      update->presentation != renderer.presentationSource())
    return false;
  if (candidate.orientation != renderer.getOrientation()) return false;
  if (update->presentation->replay == ToolbarReceipt::replay)
    return static_cast<const ToolbarReceipt*>(update->presentation->owner)->reader == candidate.reader;
  return static_cast<const ToolbarPresentation*>(update->presentation->owner)->reader == candidate.reader;
}

bool borrowPendingToolbar(const PresentationSource& source, PresentationSource::Use use, void* context) {
  auto* update = ToolbarUpdate::pending();
  if (!update || update->presentation != &source) return false;
  // The screenshot settles DTM1 before its feedback. Its rows remain borrowed until the callback returns.
  ++update->references;
  PresentationRows rows{update, [](void* owner, uint8_t* out, int first, int count) {
                          return static_cast<ToolbarUpdate*>(owner)->paintRows(out, first, count);
                        }};
  use(context, rows);
  update->drop();
  return true;
}
}  // namespace

extern "C" XpFrozenEpubPage* xp_native_borrow_reader_page(const void* owner) { return OpenReaderPage::borrow(owner); }

void beginReaderSleepPage() {
  if (!display.usesBandPath()) return;
  RenderLock lock;
  auto* registry = ReaderPageRegistry::current();
  if (!registry) return;
  registry->sleeping = true;
  auto* update = ToolbarUpdate::pending();
  if (update && update->presentation && update->presentation == renderer.presentationSource())
    registry->rememberSleepPage(update->page.get());
}

// The application already holds the render lock. Transfer the registry's
// single retained reference to the incoming Rust owner for immediate release.
extern "C" XpFrozenEpubPage* xp_native_sleep_take_page() {
  auto* registry = ReaderPageRegistry::current();
  if (!registry) return nullptr;
  registry->sleeping = false;
  return registry->sleep.release();
}

void endReaderSleepPage() {
  if (!display.usesBandPath()) return;
  auto release = [] {
    if (auto* registry = ReaderPageRegistry::current()) {
      registry->sleeping = false;
      registry->sleep.reset();
    }
  };
  if (RenderLock::heldByCaller()) return release();
  RenderLock lock;
  release();
}

extern "C" void* xp_native_toolbar_prepare(void* owner, XpFrozenEpubPage* page, const XpUiScene* scene,
                                           const XpUiPaint* paint, const OptionPopup* popup,
                                           const ReaderActionLabels* labels, bool deferred, size_t stagedBytes,
                                           void* history) {
  const bool direct = display.getController() == HalDisplay::Controller::UC8253;
  auto frame = makeUniqueNoThrow<ToolbarUpdate>(direct ? XpUiScene{} : *scene, deferred);
  if (!frame) return nullptr;
  const XpUiPlan* overlay = nullptr;
  if (direct) {
    struct Layers {
      XpFrozenEpubPage* page;
      ToolbarPlan overlay;
    };
    constexpr size_t planBudget = 24 * 1024 - sizeof(ToolbarUpdate) - sizeof(Layers) - 16;
    if (stagedBytes >= planBudget) return nullptr;
    auto layers = makeUniqueNoThrow<Layers>();
    const XpUiRecorder resources{const_cast<XpUiPaint*>(paint),
                                 [](void* p, uint32_t handle, uint32_t generation) {
                                   const auto& paint = *static_cast<XpUiPaint*>(p);
                                   return paint.resource_valid(paint.context, handle, generation) != 0;
                                 },
                                 [](void* p, XpUiPlan*, const XpUiCommand* c, XpUiRect clip, const uint8_t*, size_t) {
                                   const auto& paint = *static_cast<XpUiPaint*>(p);
                                   paint.resource(paint.context, nullptr, c, clip);
                                   return true;
                                 }};
    if (!layers || !layers->overlay.record(*scene, resources, labels, popup, popup ? popup->currentSelection() : 0,
                                           planBudget - stagedBytes))
      return nullptr;
    auto* item = ToolbarReceipt::save(owner, *scene, *paint, labels, popup, xp_epub_toolbar_image_state(page));
    if (!item) return nullptr;
    layers->page = page;
    overlay = layers->overlay.plan.get();
    if (!frame->prepareRaster(
            [](void* owner, const XpGlyphTarget& band) {
              auto& layers = *static_cast<Layers*>(owner);
              return xp_epub_frozen_rows(layers.page, band.buffer, band.originY, band.rows) &&
                     xp_ui_plan_replay(layers.overlay.plan.get(), &band);
            },
            layers.release(), [](void* p) { delete static_cast<Layers*>(p); }) ||
        !frame->install() || !frame->preparedBand(residentpanel::first(), residentpanel::firstRows()))
      return nullptr;
    frame->presentation = &item->source;
  } else {
    if (!prepareToolbarLayers(*frame, page, *paint, labels) || (popup && !frame->prepareReaderDialog(*popup)))
      return nullptr;
    if (auto* item = ToolbarPresentation::describeScene(owner, *scene, *paint, popup)) frame->record(item->receipt);
    if (!frame->install()) return nullptr;
  }
  if (!frame->listWindow(ListBandPresentation::WindowScreen::Toolbar, history, overlay)) return nullptr;
  if (popup) popup->publishGeometry();
  frame->page.reset(page);
  frame->open.record(owner, page);
  return frame.release();
}

extern "C" bool xp_native_toolbar_release(void* frame, const PresentationSource* previous) {
  std::unique_ptr<ToolbarUpdate> finished(static_cast<ToolbarUpdate*>(frame));
  const auto* published = finished->presentation;
  const bool committed = !published || finished->bands() >= (residentpanel::height() + DetachedRows::bandHeight - 1) /
                                                                DetachedRows::bandHeight;
  if (!published) {
    published = finished->publishRecord();
  } else if (committed) {
    renderer.publishPresentation(published);
  } else {
    // displayBuffer clears its source even when the replacement upload fails.
    renderer.publishPresentation(previous);
    published = nullptr;
  }
  LOG_INF("FBF", "Reader toolbar bands=%u", finished->bands());
  if (finished->deferred && finished->deferBaseline(finished.get())) {
    finished->presentation = published;
    finished.release();
  }
  return committed;
}
#endif

extern "C" uint8_t xp_native_render_target(XpPageTarget* out) {
  renderer.pageTargetFacts(*out);
  return renderer.getFontCacheManager() != nullptr;
}

#ifndef XP_APP_TEST
// The render lock keeps the live dialog and its terminated labels stable. Only
// the SDK owns touch state and publication of the next interaction generation.
struct ReaderOptionAccess {
  static constexpr int32_t liveTitle = -1;
  struct Source {
    const OptionPopup* live;
    const class SavedOptionDialog* saved;
    int32_t selection;  // Other values select the load-error message.
  };
  int32_t (*begin)(const Source*, int16_t, XpAppText*, XpUiRect*);
  int32_t (*window)(const Source*, XpUiRect, int32_t, int32_t*);
  XpAppText (*row)(const Source*, XpUiRect, int32_t, bool, uint8_t*);
  void (*publish)(const OptionPopup*);

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  const PresentationSource* (*source)();
  uint32_t (*unprepared)(const OptionPopup*, int32_t*);
  const char* (*label)(const void*, uint32_t);
  int32_t (*selection)(const OptionPopup*);
  bool (*submit)(const PresentationSource*, const OptionPopup*, int32_t, decltype(PopupRequest::refresh));
  int32_t uiFont;
#if FREEINK_UC8253_RESIDENT_ONLY
  static_assert(sizeof(DetachedRows::Operations) == 7 * sizeof(void*));
  static_assert(offsetof(DetachedRows::Operations, planBytes) == 5 * sizeof(void*));
  void (*commit)(OptionPopup*, int32_t, uint8_t, PresentationSource::Replay);
  int32_t (*painted)(const OptionPopup*, uint8_t*);
  SavedOptionDialog* (*save)(const OptionPopup*);
  void (*release)(SavedOptionDialog*);
  void (*deliver)(void*, const DetachedRows::Operations*, PresentationSource::Use, void*, DetachedRows*);
#endif

  static uint32_t pending(const OptionPopup* popup, int32_t* font) {
    if (popup->uiReady) return 0;
    *font = uiScaleSpec().bodyFontId;
    return 2 + popup->optionCount();
  }
  static const char* borrow(const void* raw, uint32_t index) {
    const auto& popup = *static_cast<const OptionPopup*>(raw);
    if (index == UINT32_MAX) return popup.caption();
    if (index == 0) return popup.subject();
    if (index == 1) return popup.body();
    return popup.optionLabel(index - 2);
  }
  // The list owns the row loan and the commit-time refresh hook.
  static bool request(const PresentationSource* source, const OptionPopup* popup, int32_t selected,
                      decltype(PopupRequest::refresh) refresh) {
    const Rect bounds{};
    struct Update {
      PopupRequest request;
      bool drawn = false;
    } update{{nullptr, bounds, selected, refresh, popup}};
    source->withPresentationRows(
        [](void* p, PresentationRows& rows) {
          auto& update = *static_cast<Update*>(p);
          update.drawn = rows.popup && rows.popup(rows.owner, update.request);
        },
        &update);
    return update.drawn;
  }
#if FREEINK_UC8253_RESIDENT_ONLY
  static void lend(void* owner, const DetachedRows::Operations* ops, PresentationSource::Use use, void* context,
                   DetachedRows* out) {
    DetachedRows rows;
    rows.adopt(owner, *ops);
    PresentationSource::deliver(rows, use, context, out);
  }
  static void remember(OptionPopup* popup, int32_t selection, uint8_t orientation, PresentationSource::Replay replay) {
    popup->paintedSelection = selection;
    popup->paintedOrientation = orientation;
    renderer.publishPresentation(popup, replay);
  }
  static int32_t read(const OptionPopup* popup, uint8_t* orientation) {
    *orientation = popup->paintedOrientation;
    return popup->paintedSelection;
  }
#endif
#endif

  static int32_t start(const Source* source, int16_t line, XpAppText* title, XpUiRect* bounds) {
    const auto* popup = source->live;
    if (source->selection < 0 && !popup->isActive()) return 0;
    refreshSharedUiThemeTokens(line);
    const auto safe = UITheme::getInstance().getScreenSafeArea(renderer, true, false);
    *bounds = {int16_t(safe.x), int16_t(safe.y), int16_t(safe.width), int16_t(safe.height)};
#if FREEINK_UC8253_RESIDENT_ONLY
    if (source->saved) {
      const auto* message = source->saved->body();
      *title = text(message ? message : "");
      return source->saved->optionCount();
    }
#endif
    *title = text(source->selection == liveTitle ? popup->title : popup->message);
    popup->interactions.beginPublishCycle();
    popup->interactions.clear();
    return popup->optionCount();
  }

  static int32_t open(const Source* source, XpUiRect rect, int32_t visible, int32_t* selected) {
    namespace fui = freeink::ui;
    *selected = source->selection;
#if FREEINK_UC8253_RESIDENT_ONLY
    if (source->saved) return source->saved->firstOption;
#endif
    const auto* popup = source->live;
    const int current = popup->selectedIndex.load();
    if (*selected < 0) *selected = current;
    const int first =
        *selected == current ? popup->updateWindow(*selected, visible, popup->optionCount()) : popup->firstOption;
    popup->interactions.addInteraction(
        {{rect.x, rect.y, rect.w, rect.h}, OptionPopup::ACTION_CHROME, 0, fui::InputTouch, fui::StateNormal, 0});
    return first;
  }

  static XpAppText hit(const Source* source, XpUiRect rect, int32_t index, bool selected, uint8_t* state) {
    namespace fui = freeink::ui;
#if FREEINK_UC8253_RESIDENT_ONLY
    if (source->saved) {
      *state = selected ? 1 : 0;
      return text(source->saved->optionLabel(index));
    }
#endif
    const auto* popup = source->live;
    const fui::Rect screen{0, 0, int16_t(renderer.getScreenWidth()), int16_t(renderer.getScreenHeight())};
    const auto hit =
        fui::ensureMinTouchRect({rect.x, rect.y, rect.w, rect.h}, fui::DeviceContext{}.minTouchSize, screen);
    const auto base = selected ? fui::StateFocused : fui::StateNormal;
    popup->interactions.addInteraction({hit, OptionPopup::ACTION_OPTION, int16_t(index), fui::InputTouch, base, 0});
    const auto flags = popup->interactions.stateFor(OptionPopup::ACTION_OPTION, index, base);
    *state = fui::hasState(flags, fui::StateActive) ? 2 : fui::hasState(flags, fui::StateFocused) ? 1 : 0;
    return text(popup->ownedStrings[index]);
  }

  static void finish(const OptionPopup* popup) {
    popup->interactions.publish();
    popup->uiReady = true;
  }
};
extern "C" const ReaderOptionAccess XP_EPUB_OPTIONS{
    ReaderOptionAccess::start,
    ReaderOptionAccess::open,
    ReaderOptionAccess::hit,
    ReaderOptionAccess::finish,
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
    [] { return renderer.presentationSource(); },
    ReaderOptionAccess::pending,
    ReaderOptionAccess::borrow,
    [](const OptionPopup* p) -> int32_t { return p->currentSelection(); },
    ReaderOptionAccess::request,
    UI_12_FONT_ID,
#if FREEINK_UC8253_RESIDENT_ONLY
    ReaderOptionAccess::remember,
    ReaderOptionAccess::read,
    [](const OptionPopup* p) { return SavedOptionDialog::capture(*p).release(); },
    [](SavedOptionDialog* p) { delete p; },
    ReaderOptionAccess::lend,
#endif
#endif
};
#endif

#ifndef XP_APP_TEST
static void disableSyncSleep() { WiFi.setSleep(false); }
#endif

const XpEpubLeaves& rustEpubResources(GfxRenderer& renderer, MappedInputManager& input) {
  static GfxRenderer* const target = &renderer;
  static MappedInputManager* const mapped = &input;
  static const XpEpubLeaves leaves{
      .render_margins = [](int32_t* margins) { readMargins(*target, margins); },
      .render_geometry =
          [](XpEpubGeometry* out) {
            *out = {};
            out->width = target->getScreenWidth();
            out->height = target->getScreenHeight();
#ifdef XP_APP_TEST
            out->status_height = UITheme::getInstance().getStatusBarHeight();
#else
            out->status_height = UITheme::getReaderStatusBarHeight();
#endif
            out->progress_height = UITheme::getInstance().getProgressBarHeight();
            out->status_margin = UITheme::getInstance().getMetrics().statusBarVerticalMargin;
            out->ui_font_12 = UI_12_FONT_ID;
            out->title_mode = SETTINGS.statusBarSpec().titleMode;
            out->has_framebuffer = target->canDrawReaderUi();
            out->xteink_panel = gpio.isXteinkDevice() || BoardConfig::isX4Pro() || BoardConfig::isX4Classic() ||
                                BoardConfig::isEegoA4();
            out->a4 = BoardConfig::isEegoA4();
            out->has_font_cache = target->getFontCacheManager() != nullptr;
#if defined(XP_STRIP_RENDER) && XP_STRIP_RENDER
            out->strip_enabled = true;
#endif
          },
      .render_restore_bw = [](uint8_t resync) { target->restoreBwBuffer(resync != 0); },
      .render_discard_bw = [] { target->discardStoredBwBuffer(); },
      .render_orientation = [](uint8_t orientation) { ReaderUtils::applyOrientation(*target, orientation); },
      .loan_count = [] { return target->frameBufferLoanCount(); },
// app-test keeps the legacy open/stream facade; shipping uses split reader primitives.
#ifdef XP_APP_TEST
      .protection_open = [](XpAppText path, XpAppTextSink error, void* context) -> void* {
        std::string message;
        auto protection = freeink::content::openProtectedBook(owned(path), message);
        if (!message.empty()) error(context, text(message));
        return protection.release();
      },
      .protection_close = [](void* protection) { delete static_cast<freeink::content::ContentDecryptor*>(protection); },
      .protection_encrypted = [](void* protection, XpAppText path) -> uint8_t {
        return static_cast<freeink::content::ContentDecryptor*>(protection)->isEncrypted(owned(path));
      },
      .protection_size = [](void* protection, XpAppText path) -> uint32_t {
        return static_cast<freeink::content::ContentDecryptor*>(protection)->decryptedSize(owned(path));
      },
      .protection_stream = [](void* protection, XpAppText path, XpBookSink sink, void* context) -> uint8_t {
        struct Output {
          XpBookSink sink;
          void* context;
        } output{sink, context};
        return static_cast<freeink::content::ContentDecryptor*>(protection)
            ->decryptToSink(
                owned(path),
                [](void* raw, const uint8_t* bytes, size_t size) {
                  const auto& out = *static_cast<Output*>(raw);
                  return out.sink(out.context, bytes, size) != 0;
                },
                &output);
      },
#else
      .protection_index = freeink::content::readerProtectionIndex,
      .protection_close = [](void* protection) { freeink::content::readerProtectionClose(protection); },
      .protection_encrypted = [](void* protection, XpAppText path) -> uint8_t {
        return freeink::content::readerProtectionEncrypted(protection, owned(path));
      },
      .protection_size = [](void* protection, XpAppText path) -> uint32_t {
        return freeink::content::readerProtectionSize(protection, owned(path));
      },
      .protection_stream = freeink::content::readerProtectionStream,
#endif
      .file_seek = [](void* file, uint32_t offset) -> uint8_t { return static_cast<HalFile*>(file)->seek(offset); },
      .file_size = [](void* file) -> uint32_t { return static_cast<HalFile*>(file)->size(); },
      .path_remove_tree = [](XpAppText path) -> uint8_t { return Storage.removeDir(pathText(path)); },

      .storage_read_release = [](void* storage) { std::destroy_at(static_cast<String*>(storage)); },
#ifdef XP_APP_TEST
      .paint_dither = [](int32_t x, int32_t y, int32_t width,
                         int32_t height) { target->fillRectDither(x, y, width, height, Color::LightGray); },
#endif
      .paint_pixel = [](int32_t x, int32_t y) { target->drawPixel(x, y, false); },
#ifdef XP_APP_TEST
      .paint_status =
          [](const XpEpubStatus* value) {
            GUI.drawStatusBar(*target, value->book_progress, value->page, value->pages, owned(value->title), 0,
                              value->y_offset, true, value->bookmarked != 0, value->building != 0);
          },
#else
      .status_facts =
          [](XpEpubStatusFacts* out, uint8_t phase) {
            if (phase < XP_EPUB_STATUS_COMMIT) {
              captureStatusLayout(*target, out, BookmarkStatusIcon + 4);
            }
            if (phase == XP_EPUB_STATUS_PREPARE) return;
            auto sampleClock = [&] {
              out->clock_valid =
                  out->clock_mode && out->clock_available &&
                  halClock.formatTime(reinterpret_cast<char*>(out->clock), sizeof(out->clock), out->clock_12h);
            };
            if (phase != XP_EPUB_STATUS_XTC_COMMIT) sampleClock();
            if (out->show_battery) {
              out->battery_percent = powerManager.getBatteryPercentage();
              out->charging = gpio.isUsbConnected();
            }
            if (phase == XP_EPUB_STATUS_XTC_COMMIT) sampleClock();
          },
#endif
#if defined(XP_SD_FONT_CATALOG) && !defined(XP_APP_TEST)
      .fonts_ensure_loaded =
          [](uint32_t action, XpSdSettings* settings, XpSdContinuation*) {
            SdCardFontSystem::fontSettingsEffect(static_cast<XpSdAction>(action), *settings);
          },
#else
      .fonts_ensure_loaded = [] { sdFontSystem.ensureLoaded(*target); },
#endif
#ifdef XP_APP_TEST
      .fonts_release_caches =
          [] {
            if (auto* cache = target->getFontCacheManager()) cache->releaseSdFontCaches();
          },
      .fonts_prewarm_begin = [](XpEpubFontScan* storage) -> uint8_t { return physicalPrewarmBegin(*target, storage); },
      .fonts_prewarm_finish_scan = physicalPrewarmFinish,
      .fonts_prewarm_drop = physicalPrewarmDrop,
      .fonts_take_corrupt_notice = []() -> uint8_t { return SdCardFont::takeCorruptGlyphNotice(); },
#endif
#ifndef XP_SD_FONT_CATALOG
      .font_sizes = [](XpAppText family, XpAppTextSink sink, void* context) -> uint8_t {
        // Families borrow NUL-terminated owner or settings storage.
        const auto sizes = readerFontPointSizes(&sdFontSystem.registry(), pathText(family));
        return sink(context, {sizes.data(), sizes.size()});
      },
#endif
      .settings_snapshot =
          [](uint8_t resolveFont, XpEpubSettings* out) {
            const auto& settings = SETTINGS;
#if defined(XP_SD_FONT_CATALOG) && !defined(XP_APP_TEST)
            const int font = 0;
#else
            const int font = resolveFont ? settings.getReaderFontId() : 0;
#endif
            *out = {.font = font,
                    .orientation = settings.orientation,
                    .font_size = settings.fontPointSize,
                    .line_spacing = settings.lineSpacing,
                    .alignment = settings.paragraphAlignment,
                    .focus_reading = settings.focusReadingEnabled,
                    .screen_margin = settings.screenMargin,
                    .text_aa = settings.textAntiAliasing,
                    .embedded_style = settings.embeddedStyle,
                    .remove_read_recents = settings.removeReadBooksFromRecents,
                    .move_finished = settings.moveFinishedToReadFolder,
                    .menu_style = settings.readerMenuStyle,
                    .long_menu = settings.longPressMenuFunction,
                    .long_button = settings.longPressButtonBehavior,
                    .short_power = settings.shortPwrBtn,
                    .tilt = settings.tiltPageTurn,
                    .touch_controls = settings.touchReaderControls,
                    .page_gesture = settings.pageTurnGesture,
                    .previous_gesture = settings.previousPageGesture,
                    .show_menu = settings.showReaderMenu,
                    .back_to_browser = settings.backShortToFileBrowser,
                    .screen_inverted = settings.screenInverted,
                    .ble_enabled = settings.ble.enabled,
                    .dictionary_available = static_cast<uint8_t>(settings.dictionaryName[0] != '\0'),
                    .refresh_frequency = settings.refreshFrequency,
                    .font_family = text(settings.sdFontFamilyName)};
          },
      .settings_render_spec =
          [](uint16_t width, uint16_t height, XpEpubRenderSpec* out) {
#ifdef XP_APP_TEST
            const auto spec = SETTINGS.readerRenderSpec(width, height);
            *out = {.font = spec.fontId,
                    .compression = spec.lineCompression,
                    .width = spec.viewportWidth,
                    .height = spec.viewportHeight,
                    .paragraph_spacing = spec.extraParagraphSpacing,
                    .paragraph_indent = spec.paragraphIndentSpaces,
                    .character_spacing = spec.characterSpacing,
                    .word_spacing_percent = spec.wordSpacingPercent,
                    .alignment = spec.paragraphAlignment,
                    .hyphenation = spec.hyphenationEnabled,
                    .embedded_style = spec.embeddedStyle,
                    .images = SETTINGS.imageRendering,
                    .focus_reading = spec.focusReadingEnabled,
                    .publisher_fonts = static_cast<uint8_t>(spec.publisherFonts)};
#else
            const auto& settings = SETTINGS;
            *out = {.font = 0,
                    .compression = 0,
                    .width = width,
                    .height = height,
                    .paragraph_spacing = static_cast<uint8_t>(settings.extraParagraphSpacing != 0),
                    .paragraph_indent = settings.paragraphIndentSpaces,
                    .character_spacing = settings.getCharacterSpacing(),
                    .word_spacing_percent = settings.wordSpacing,
                    .alignment = settings.paragraphAlignment,
                    .hyphenation = static_cast<uint8_t>(settings.hyphenationEnabled != 0),
                    .embedded_style = static_cast<uint8_t>(settings.embeddedStyle != 0),
                    .images = settings.imageRendering,
                    .focus_reading = static_cast<uint8_t>(settings.focusReadingEnabled != 0),
                    .publisher_fonts = 0};
#if CROSSPOINT_VECTOR_FONTS
            if (settings.embeddedStyle && settings.publisherFonts <= 2) out->publisher_fonts = settings.publisherFonts;
#endif
#endif
          },
      .settings_orientation = [](uint8_t value) { SETTINGS.orientation = value; },
      .settings_font_size = [](uint8_t value) { SETTINGS.fontPointSize = value; },
      .settings_line_spacing = [](uint8_t value) { SETTINGS.lineSpacing = value; },
      .settings_alignment = [](uint8_t value) { SETTINGS.paragraphAlignment = value; },
      .settings_focus_reading = [](uint8_t value) { SETTINGS.focusReadingEnabled = value; },
      .settings_inversion = [](uint8_t value) { SETTINGS.screenInverted = value; },
      .settings_ble_enabled = [](uint8_t value) { SETTINGS.ble.enabled = value; },
#ifdef XP_APP_TEST
      .settings_save = [] { SETTINGS.saveToFile(); },
#endif
      .input_sources = []() -> const XpUiReaderInputServices* {
        static const auto services = ReaderUtils::inputSources(*mapped);
        return &services;
      },
      .input_facts =
          [](uint8_t home, XpEpubInputFacts* out) {
            *out = {};
            out->held_ms = mapped->getHeldTime(static_cast<HomeButtonAction>(home));
            for (uint8_t button = HalGPIO::BTN_BACK; button <= HalGPIO::BTN_POWER; ++button) {
              if (gpio.isPressed(button)) out->raw_held |= 1u << button;
            }
            out->raw_edges = gpio.wasAnyPressed() || gpio.wasAnyReleased();
            out->remote_click = mapped->hasRemoteClick();
            out->touch = mapped->hasTouch();
            out->board_touch = BoardConfig::hasTouch();
            out->home_action = home;
            out->slide_owns_light = slideSwitchOwnsLight();
            out->ble_paired = SETTINGS.ble.peerAddr[0] != '\0';
            out->slide_owns_night = slideSwitchOwns(CrossPointSettings::SLIDE_SWITCH_NIGHT_MODE);
          },
      .input_pressed = [](uint32_t button) -> uint8_t { return mapped->isPressed(inputButton(button)); },
      .input_screen_point = [](uint8_t kind, int32_t* x, int32_t* y) -> uint8_t {
        int hitX = 0, hitY = 0;
        switch (kind) {
          case 0:
            if (!mapped->wasScreenLongPress(hitX, hitY)) return 0;
            break;
          case 1:
            if (mapped->wasSwipe(&hitX, &hitY) == MappedInputManager::SwipeDir::None) return 0;
            break;
          default:
            return 0;
        }
        *x = hitX;
        *y = hitY;
        return 1;
      },
      .input_screen_tap = [](int32_t* x, int32_t* y) -> uint8_t {
        int hitX = 0, hitY = 0;
        if (!mapped->wasScreenTapped(hitX, hitY)) return 0;
        *x = hitX;
        *y = hitY;
        return 1;
      },
      .input_raw_contact = []() -> uint8_t { return gpio.rawInputActive(); },
      .render_busy = []() -> uint8_t { return RenderLock::peek(); },
      .file_open_read = [](XpAppText path, XpAppText origin) -> void* {
        auto file = makeUniqueNoThrow<HalFile>();
        if (!file || !Storage.openFileForRead(pathText(origin), pathText(path), *file)) return nullptr;
        return file.release();
      },
      .file_open_write = [](XpAppText path, XpAppText origin) -> void* {
        auto file = makeUniqueNoThrow<HalFile>();
        if (!file || !Storage.openFileForWrite(pathText(origin), pathText(path), *file)) return nullptr;
        return file.release();
      },
      .file_read = [](void* file, uint8_t* bytes, uint32_t length) -> int32_t {
        return static_cast<HalFile*>(file)->read(bytes, length);
      },
      .file_write = [](void* file, const uint8_t* bytes, uint32_t length) -> uint32_t {
        return static_cast<HalFile*>(file)->write(bytes, length);
      },
      .file_close = [](void* raw) -> uint8_t {
        auto* file = static_cast<HalFile*>(raw);
        if (!file) return 0;
        const bool ok = file->close();
        delete file;
        return ok;
      },
      .path_remove = [](XpAppText path) -> uint8_t { return Storage.remove(pathText(path)); },
      .path_rename = [](XpAppText from, XpAppText to) -> uint8_t {
        return Storage.rename(pathText(from), pathText(to));
      },
      .path_mkdir = [](XpAppText path) -> uint8_t { return Storage.mkdir(pathText(path)); },
      .native_path_hash = [](XpAppText path) -> uint64_t { return std::hash<std::string_view>{}(view(path)); },
      .heap_snapshot = [](XpEpubHeap* out) { *out = {ESP.getFreeHeap(), ESP.getMaxAllocHeap()}; },
#ifdef XP_APP_TEST
      .radio_status =
          [](XpEpubRadio* out, XpEpubPeer* peer) {
            const auto status = bleturner::status();
            *out = {};
            out->compiled_in = status.compiledIn;
            out->running = status.running;
            out->starting = status.starting;
            out->stopping = status.stopping;
            out->note = static_cast<uint8_t>(bleturner::linkNote());
            if (peer) {
              *peer = {};
              const auto linked = bleturner::linked();
              snprintf(reinterpret_cast<char*>(peer->name), sizeof(peer->name), "%s", linked.name);
              snprintf(reinterpret_cast<char*>(peer->addr), sizeof(peer->addr), "%s", linked.addr);
            }
          },
      .radio_before_build = []() -> uint8_t {
        return bleturner::beforeChapterBuild() != bleturner::BuildRelease::NotHeld;
      },
      .radio_settle_start = [] { bleturner::settleStart(); },
      .radio_holds_heap = []() -> uint8_t { return bleturner::holdsHeap(); },
      .radio_after_paint = [] { bleturner::afterPaint(); },
      .radio_switch_off = [] { bleturner::switchOff(); },
      .radio_request_connect = [] { bleturner::requestConnect(); },
#else
      .radio_peer =
          [](XpEpubPeer* peer) {
            *peer = {};
            const auto linked = bleturner::linked();
            snprintf(reinterpret_cast<char*>(peer->name), sizeof(peer->name), "%s", linked.name);
            snprintf(reinterpret_cast<char*>(peer->addr), sizeof(peer->addr), "%s", linked.addr);
          },
#endif
#ifdef XP_APP_TEST
      .trusted_now = [] { return trustedtime::trustedNow(); },
      .trusted_sync = [](uint32_t timeout) -> uint8_t { return trustedtime::syncNow(timeout); },
#else
      .time_services = trustedtime::readerServices,
      .time_start_sync = trustedtime::readerStartSync,
#endif
      .wifi_connected = []() -> uint8_t { return WiFi.status() == WL_CONNECTED; },
      .wifi_disconnect = [](uint8_t off) { WiFi.disconnect(off != 0); },
#ifdef XP_APP_TEST
      .restart_reader = [] { silentRestartToReader(); },
#else
      .restart_reader = [](uint8_t phase) -> uint8_t {
        switch (static_cast<XpEpubRestartPhase>(phase)) {
          case XP_EPUB_RESTART_PREPARE:
            return prepareSilentRestartToReader();
          case XP_EPUB_RESTART_FINISH:
            finishSilentRestart();
            return 1;
        }
        return 0;
      },
#endif
#ifndef XP_APP_TEST
      .text_storage = [](uint8_t operation, void* storage,
                         void* data) { textsettings::storage(*target, *mapped, operation, storage, data); },
#endif
      .selection_layout = [](XpUiSelectionLayout* out) { *out = selectionLayoutFacts(*target, *mapped); },
#ifndef XP_APP_TEST
      .sync_disable_sleep = disableSyncSleep,
#endif
      .popup_open = []() -> void* { return makeUniqueNoThrow<OptionPopup>().release(); },
      .popup_close =
          [](void* handle) {
#if FREEINK_UC8253_RESIDENT_ONLY && !defined(XP_APP_TEST)
            target->forgetDirectPresentation(handle);
#endif
            delete static_cast<OptionPopup*>(handle);
          },
      .popup_active = [](void* handle) -> uint8_t { return static_cast<OptionPopup*>(handle)->isActive(); },
      .popup_show =
          [](void* handle, XpAppText title, XpAppText message, uint32_t count, int32_t selected,
             uint8_t (*label)(void*, uint32_t, XpAppTextSink, void*), void* labelContext,
             void (*choose)(void*, int32_t), void* choiceContext) {
            assert(count <= INT32_MAX);
            static_cast<OptionPopup*>(handle)->show(
                pathText(title), pathText(message), static_cast<int>(count), selected,
                [label, labelContext](int index, std::string& output) {
                  const auto copy = [](void* context, XpAppText value) -> uint8_t {
                    auto& destination = *static_cast<std::string*>(context);
                    if (value.len)
                      destination.assign(reinterpret_cast<const char*>(value.data), value.len);
                    else
                      destination.clear();
                    return 1;
                  };
                  if (!label(labelContext, index, copy, &output)) output.clear();
                },
                [choose, choiceContext](int index) { choose(choiceContext, index); });
          },
      .popup_dismiss = [](void* handle) { static_cast<OptionPopup*>(handle)->dismiss(); },
      .popup_input =
          [](void* handle, uint8_t home, XpEpubPopupInput* out) {
            auto& popup = *static_cast<OptionPopup*>(handle);
            *out = {};
            out->consumed = popup.handleInput(*mapped, [&] { out->changed = 1; }, static_cast<HomeButtonAction>(home));
            out->active = popup.isActive();
          },
#ifdef XP_APP_TEST
      .popup_paint = [](void* handle) { static_cast<OptionPopup*>(handle)->render(*target); },
#endif
      .end_open = [](const XpUiReaderListState* initial) -> void* {
        return makeUniqueNoThrow<EndOfBookOptions>(*target, *initial).release();
      },
      .end_close = [](void* handle) { delete static_cast<EndOfBookOptions*>(handle); },
      .end_load = [](void* handle, XpAppText path,
                     XpAppText home) { static_cast<EndOfBookOptions*>(handle)->loadOnce(owned(path), view(home)); },
      .end_menu_active = [](void* handle) -> uint8_t { return static_cast<EndOfBookOptions*>(handle)->menuActive(); },
      .end_input =
          [](void* handle, uint8_t phase, XpEpubEndInput* frame) {
            static_assert(sizeof(std::string) <= sizeof(frame->storage) && alignof(std::string) <= alignof(uintptr_t));
            auto& end = *static_cast<EndOfBookOptions*>(handle);
            auto* path = reinterpret_cast<std::string*>(frame->storage);
            switch (phase) {
              case XP_EPUB_END_LOCK:
                new (path) std::string();
                frame->loan = end.lockInput();
                break;
              case XP_EPUB_END_FINISH:
                end.finishInput(frame->loan, frame->result, *path);
                frame->path = text(*path);
                break;
              case XP_EPUB_END_RELEASE:
                std::destroy_at(path);
                break;
            }
          },
      .end_view = [](void* handle, uint8_t phase,
                     XpEpubEndView* frame) { static_cast<EndOfBookOptions*>(handle)->view(phase, *frame, *mapped); },

      .state_open_path = [] { return text(APP_STATE.openEpubPath); },
      .state_set_open_path =
          [](XpAppText path) { APP_STATE.openEpubPath.assign(reinterpret_cast<const char*>(path.data), path.len); },
      .state_reset_reader_count = [] { APP_STATE.readerActivityLoadCount = 0; },
#ifdef XP_APP_TEST
      .state_save = [] { APP_STATE.saveToFile(); },
#else
      .store_document =
          [](uint8_t operation, void* storage, XpStoreSink* sink, XpStorePersistOps* file, XpStoreState* state) {
            enum class Operation : uint8_t { State, Close };
            switch (static_cast<Operation>(operation)) {
              case Operation::State:
                APP_STATE.beginReaderSave(CrossPointState::getFilePath(), storage, sink, file);
                *state = APP_STATE.readerView();
                break;
              case Operation::Close:
                PersistableStoreBase::endReaderSave(storage);
                break;
            }
          },
#endif
      .has_sync_credentials = []() -> uint8_t { return KOREADER_STORE.hasCredentials(); },
#ifdef XP_APP_TEST
      .has_exit_subscriber = []() -> uint8_t { return pluginevents::anySubscriber(pluginevents::Event::ReaderExit); },
#endif
      .subscribers = pluginevents::subscriptionView,
#ifdef XP_APP_TEST
      .document_id = [](XpAppText path, XpAppTextSink sink, void* context) -> uint8_t {
        const auto document = KOReaderDocumentId::calculate(owned(path));
        return sink(context, text(document));
      },
#else
      .document_io = readerDocumentIo,
#endif
#ifdef XP_APP_TEST
      .emit_open =
          [](XpAppText path) {
            const pluginevents::Var vars[] = {{"book", pathText(path)}};
            pluginevents::emit(pluginevents::Event::ReaderOpen, vars, std::size(vars));
          },
      .emit_exit = emitExit,
      .emit_session = emitSession,
#else
      .event_codec = pluginevents::eventCodec,
      .event_append = pluginevents::eventAppend,
#endif
      .log =
          [](uint8_t severity, XpAppText origin, XpAppText message) {
            char tag[16]{};
            assert(origin.len < sizeof(tag));
            memcpy(tag, origin.data, origin.len);
            const auto* bytes = reinterpret_cast<const char*>(message.data);
            switch (severity) {
              case 0:
                LOG_DBG(tag, "%.*s", static_cast<int>(message.len), bytes);
                break;
              case 1:
                LOG_ERR(tag, "%.*s", static_cast<int>(message.len), bytes);
                break;
              case 2:
                LOG_INF(tag, "%.*s", static_cast<int>(message.len), bytes);
                break;
              default:
                break;
            }
          },
#ifdef XP_APP_TEST
      .font_text_advance = [](XpAppText value, int32_t font, uint8_t style, int8_t spacing) -> int32_t {
        return target->getTextAdvanceX(font, pathText(value), static_cast<EpdFontFamily::Style>(style), spacing);
      },
#endif
      .log_enabled = [](uint8_t severity) -> uint8_t {
#ifdef ENABLE_SERIAL_LOG
        switch (severity) {
          case 0:
            return LOG_LEVEL >= 2;
          case 1:
            return LOG_LEVEL >= 0;
          case 2:
            return LOG_LEVEL >= 1;
          default:
            return 0;
        }
#else
        static_cast<void>(severity);
        return 0;
#endif
      },
      .input_snapshot = [](uint8_t home,
                           XpUiInput* out) { *out = rustInputSnapshot(*mapped, static_cast<HomeButtonAction>(home)); },
      .cache_lock = [] { BookMetadataCache::lockReadCursor(); },
      .cache_unlock = [] { BookMetadataCache::unlockReadCursor(); },
      .scratch_claim = [](uint32_t min_len) { return buildscratch::claim(min_len); },
      .scratch_release = [](const uint8_t* bytes) { buildscratch::release(bytes); },
      .inflate_oom_log = [](XpAppText allocation,
                            uint32_t bytes) { InflateStream::logAllocationFailure(pathText(allocation), bytes); },
#ifdef XP_APP_TEST
      .build_metrics = []() -> const XpParaMetrics* { return &sectionMetrics; },
      .build_allocator = paragraphAllocator,
#else
      .build_allocator = paragraphPhysicalAllocator,
#endif
#if defined(XP_APP_TEST) || !defined(XP_SD_FONT_CATALOG)
      .font_variant = [](int32_t font, float scale) -> int32_t {
#if defined(XP_SD_FONT_CATALOG) && !defined(XP_APP_TEST)
        return target->resolveNonSdFontVariant(font, scale);
#else
        return target->resolveFontVariant(font, scale);
#endif
      },
#endif
#ifdef XP_APP_TEST
      .font_line_height = [](int32_t font, float compression) -> int32_t {
        return compression == 0.0f ? target->getLineHeight(font) : target->getLineHeight(font, compression);
      },
#endif
#if defined(XP_APP_TEST) || !defined(XP_SD_FONT_CATALOG)
      .font_ready = [](int32_t font, int32_t fallback) -> int32_t {
#if defined(XP_SD_FONT_CATALOG) && !defined(XP_APP_TEST)
        return font == fallback || target->ensureNonSdFontLoaded(font) ? font : fallback;
#else
        return font == fallback || target->ensureFontLoaded(font) ? font : fallback;
#endif
      },
#endif
#ifdef XP_APP_TEST
      .font_codepoint = [](int32_t font, uint32_t codepoint, uint8_t style, int32_t* advance, int32_t* top) -> uint8_t {
        int32_t measuredAdvance = 0;
        int measuredTop = 0;
        const bool found = target->getCodepointMetrics(font, codepoint, static_cast<EpdFontFamily::Style>(style),
                                                       measuredAdvance, measuredTop);
        *advance = measuredAdvance;
        *top = measuredTop;
        return found;
      },
#endif
#ifdef XP_APP_TEST
      .hyphen_language = [](XpAppText language) -> int32_t {
        Hyphenator::setPreferredLanguage(owned(language));
        return Hyphenator::preferredLanguageId();
      },
#else
      .hyphen_language = Hyphenator::setPreferredLanguageId,
#endif
      .file_position = [](void* file) -> uint32_t { return static_cast<HalFile*>(file)->position(); },
      .file_flush = [](void* file) { static_cast<HalFile*>(file)->flush(); },
      .framebuffer_lend = []() -> uint8_t {
        if (!target->canDrawReaderUi()) return 0;
        target->releaseFrameBufferForBuild();
        return 1;
      },
      .framebuffer_restore =
          [](uint8_t owned) {
            if (owned && !target->restoreFrameBufferAfterBuild()) {
              LOG_ERR("GFX", "Framebuffer restore failed - restarting");
              ESP.restart();
            }
          },
#ifdef XP_APP_TEST
      .font_ascent = [](int32_t font) -> int32_t { return epubPage::fontAscent(*target, font); },
#endif
      .render_physical_query = [](uint8_t query) -> uint32_t { return physicalRenderQuery(*target, query); },
      .render_physical_operation = [](const XpEpubPhysicalOp* op) -> uint32_t {
        return physicalRenderOperation(*target, *op);
      },
      .image_read_window = physicalImageWindow,
      .display_source = physicalDisplaySource,
      .framebuffer_view = [](uint32_t* bytes) -> uint8_t* { return physicalFramebuffer(*target, bytes); },
      .child_list_theme = [](XpUiReaderTheme* theme, XpUiReaderThemeFacts* facts,
                             uint8_t toolbar) { sampleReaderChildTheme(*target, *theme, *facts, toolbar != 0); },
#ifdef XP_APP_TEST
      .child_header = [](XpUiRect bounds, XpAppText title,
                         uint8_t list) { drawReaderHeader(*target, bounds, title, list != 0); },
      .child_utility_footer = [](XpUiRect clip,
                                 const XpAppText* labels) { drawReaderUtilityFooter(*target, *mapped, clip, labels); },
#endif
      .child_qr_encode =
          [](XpAppText payload, uint8_t version, uint8_t* bitmap, size_t bytes) {
            return QrUtils::encodeModules(payload.data, payload.len, version, bitmap, bytes);
          },
#ifdef XP_APP_TEST
      .child_toolbar_icon = [](uint32_t icon, XpUiRect bounds,
                               XpUiRect clip) { drawReaderToolbarIcon(*target, icon, bounds, clip); },
      .child_clear_fonts =
          [] {
            if (auto* cache = target->getFontCacheManager()) cache->clearCache();
          },
      .child_prewarm_rows = [](int32_t font, const void* context, XpEpubChildRowText row,
                               uint32_t count) { prewarmReaderRows(*target, font, context, row, count); },
#endif
      .child_lookup_init = readerLookup::init,
      .child_lookup_drop = readerLookup::drop,
      .child_lookup_open = readerLookup::open,
      .child_lookup_index = readerLookup::index,
      .child_lookup_find = readerLookup::find,
      .child_lookup_discard = readerLookup::discard,
      .child_definition_payload_lookup = readerLookup::payloadLookup,
      .child_definition_payload_plain = DefinitionPayload::constructPlain,
      .child_definition_payload_native = DefinitionPayload::constructNative,
      .child_definition_payload_drop =
          [](XpDefinitionPayloadStorage* storage) { std::destroy_at(&DefinitionPayload::get(storage)); },
      .child_definition_heap =
          [](XpEpubHeap* out) {
            const auto heap = HalMemory::getDefaultHeap();
            *out = {heap.freeBytes, heap.largestBlockBytes};
          },
      .child_definition_payload_clear_text =
          [](XpDefinitionPayloadStorage* storage, uint8_t slot) {
            DefinitionPayload::get(storage).slot(slot).text.emplace<std::string>();
          },
      .child_definition_payload_release =
          [](XpDefinitionPayloadStorage* storage, uint8_t slot, uint8_t keepHeadword) {
            auto& payload = DefinitionPayload::get(storage).slot(slot);
            payload.releasePayload();
            if (!keepHeadword) std::string{}.swap(payload.headword);
          },
      .child_definition_payload_find = readerLookup::payloadFind,
      .child_definition_payload_commit =
          [](XpDefinitionPayloadStorage* storage) {
            auto& payload = DefinitionPayload::get(storage);
            payload.slots[0] = std::move(payload.slots[1]);
          },
      .child_definition_selection_view = DefinitionPayload::selectionView,
      .child_definition_selection_release =
          [](XpDefinitionPayloadStorage* storage) { DefinitionPayload::get(storage).selectionPages.clear(); },
      .child_definition_layout = [](XpUiDefinitionLayout* out, int32_t x, int32_t y) -> uint8_t {
        const bool headerBackHit = (x != -1 || y != -1) && HeaderBackTapTarget::containsUnpadded(x, y);
        *out = dictionaryUiDefinitionLayout(*target);
        return headerBackHit;
      },
      .child_definition_draw_header =
          [](const XpDefinitionPayloadStorage* storage, XpUiRect bounds, int32_t page, int32_t pages) {
            DefinitionPayload::get(storage).drawHeader(*target, bounds, page, pages);
          },
      .child_definition_page_bytes = [](const XpDefinitionPayloadStorage* storage, int32_t page) -> XpAppText {
        const auto& payload = DefinitionPayload::get(storage);
        const auto& pages = payload.slots[0].pages.empty() ? payload.selectionPages : payload.slots[0].pages;
        if (static_cast<size_t>(page) >= pages.size()) return {};
        const auto bytes = pages[page]->sourceBytes();
        return {bytes.data(), bytes.size()};
      },
#ifdef XP_APP_TEST
      .child_directional_hints =
          [](const XpAppText* labels) { readerLookup::directionalHints(*target, *mapped, labels); },
#endif
      .child_dictionary_popup_layout = [](XpUiDictionaryPopup* out) { readerLookup::popupLayout(*target, out); },
      .child_wait_paint = [] { activityManager.requestUpdateAndWait(); },
      .clipping_physical = &CLIPPING_PHYSICAL,
#ifdef XP_APP_TEST
      .child_list_icon =
          [](uint8_t kind, XpUiRect bounds, XpUiRect clip, uint8_t paint) {
            namespace fui = freeink::ui;
            const auto bitmap = kind == 3   ? fui::lucideDeleteIcon28()
                                : kind == 1 ? fui::bitmapFromIcon(icon_trash_2_24)
                                            : listIconFor(UIIcon::Bookmark, 32);
            const auto previous = target->getClipRect();
            target->setClipRect(clip.x, clip.y, clip.w, clip.h);
            auto canvas = makeUiTarget(*target);
            canvas.bitmap({bounds.x, bounds.y, bounds.w, bounds.h}, bitmap, fui::BitmapMode::Contain,
                          fui::Paint::solid(paint == 1 ? fui::Color::White : fui::Color::Black));
            target->setClipRect(previous[0], previous[1], previous[2], previous[3]);
          },
#endif
      .local_calendar = [](XpEpubCalendar* out) -> uint8_t {
        struct tm local;
        if (!halClock.localTime(local)) return 0;
        *out = {local.tm_year, local.tm_mon, local.tm_mday, local.tm_wday, local.tm_hour, local.tm_min};
        return 1;
      },
      .storage_read_file = [](XpAppText path, void* storage) -> XpAppText {
        static_assert(sizeof(String) <= 6 * sizeof(uintptr_t) && alignof(String) <= alignof(uintptr_t));
        auto* bytes = std::construct_at(static_cast<String*>(storage), Storage.readFile(pathText(path)));
        return {reinterpret_cast<const uint8_t*>(bytes->c_str()), bytes->length()};
      },
      .storage_write_file_atomic = [](XpAppText path, const uint8_t* bytes, uint32_t size) -> uint8_t {
        return Storage.writeFileAtomic(pathText(path), bytes, size);
      },
#ifndef XP_APP_TEST
      .protection_finish = freeink::content::readerProtectionFinish,
      .key_platform = bookkey::readerPlatform,
#endif
  };
#ifdef XP_APP_TEST
  if (!sectionMetrics.context) sectionMetrics.context = target;
#endif
  return leaves;
}

extern "C" bool xp_reader_sleep_enabled() { return KOREADER_STORE.getSyncOnSleep() && KOREADER_STORE.hasCredentials(); }
