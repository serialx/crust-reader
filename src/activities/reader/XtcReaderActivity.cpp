#include "XtcReaderActivity.h"

#include <FsHelpers.h>
#include <GfxRenderer.h>
#include <HalStorage.h>
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <FontCacheManager.h>
#include <xp_xtc_status.h>
#endif
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3 && !XP_STRIP_RENDER && !defined(XP_APP_TEST)
#include <HalClock.h>
#include <HalGPIO.h>
#include <HalPowerManager.h>
#endif
#include <I18n.h>
#include <Memory.h>

#include <algorithm>

#include "CrossPointSettings.h"
#include "ProgressFile.h"
#include "ReaderActivity.h"
#include "ReaderUtils.h"
#include "XtcReaderChapterSelectionActivity.h"
#include "components/ReaderActionPresentation.h"
#include "components/ResidentImageFrame.h"
#include "components/UITheme.h"
#include "fontIds.h"

namespace {
bool drawPagePixels(GfxRenderer& renderer, const uint8_t* bytes, uint32_t length, uint16_t width, uint16_t height,
                    uint8_t depth, uint8_t pass) {
  const XpUiXtcDiagnostics diagnostics{&renderer, [](void* p, int32_t x, int32_t y, uint8_t black) {
                                         static_cast<GfxRenderer*>(p)->drawPixel(x, y, black);
                                       }};
  struct Context {
    const uint8_t* bytes;
    uint32_t length;
    uint16_t width, height;
    uint8_t depth, pass;
    const XpUiXtcDiagnostics* diagnostics;
    bool painted = false;
  } context{bytes, length, width, height, depth, pass, &diagnostics};
  XpUiBootLayout layout{};
  layout.screen = {0, 0, static_cast<int16_t>(renderer.getScreenWidth()),
                   static_cast<int16_t>(renderer.getScreenHeight())};
  layout.view = XP_UI_BOOT_XTC_PAGE;
  XpUiCommand command{};
  const XpUiBuffer buffer{&command, nullptr, 1, 0};
  XpUiScene scene{};
  // cppcheck-suppress knownConditionTrueFalse // Width callback returns int32_t, not the enclosing bool.
  const XpUiBootMetrics metrics{nullptr, [](void*, uint32_t, int32_t, uint8_t) { return int32_t{0}; }};
  const XpUiPaint paint{&context, nullptr, nullptr,
                        [](void*, uint32_t h, uint32_t g) -> uint8_t { return h == XP_UI_BOOT_XTC_PIXELS && g == 1; },
                        [](void* p, const XpGlyphTarget* target, const XpUiCommand*, XpUiRect) {
                          auto& c = *static_cast<Context*>(p);
                          c.painted = xp_ui_xtc_pixels(target, c.bytes, c.length, c.width, c.height, c.depth, c.pass,
                                                       c.diagnostics);
                        }};
  return xp_ui_boot_view(&layout, &metrics, &buffer, &scene) && renderer.drawUiScene(scene, &paint) && context.painted;
}
bool drawPageError(GfxRenderer& renderer, const char* text
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
                   ,
                   PresentationSource::Use use = nullptr, void* owner = nullptr, DetachedRows* detached = nullptr
#endif
) {
  struct Context {
    GfxRenderer& renderer;
    const char* text;
  } context{renderer, text};
  XpUiBootLayout layout{};
  layout.screen = {0, 0, static_cast<int16_t>(renderer.getScreenWidth()),
                   static_cast<int16_t>(renderer.getScreenHeight())};
  layout.error_font = UI_12_FONT_ID;
  layout.line_height = renderer.getLineHeight(UI_12_FONT_ID);
  layout.view = XP_UI_BOOT_PAGE_ERROR;
  layout.refresh = XP_UI_FAST;
  XpUiCommand commands[2]{};
  const XpUiBuffer buffer{commands, nullptr, 2, 0};
  XpUiScene scene{};
  const XpUiBootMetrics metrics{&context, [](void* p, uint32_t handle, int32_t font, uint8_t style) -> int32_t {
                                  const auto& c = *static_cast<Context*>(p);
                                  return handle == XP_UI_BOOT_ERROR
                                             ? c.renderer.getTextWidth(font, c.text,
                                                                       static_cast<EpdFontFamily::Style>(style))
                                             : -1;
                                }};
  const XpUiPaint paint{&context, nullptr, nullptr,
                        [](void*, uint32_t h, uint32_t g) -> uint8_t { return h == XP_UI_BOOT_ERROR && g == 1; },
                        [](void* p, const XpGlyphTarget*, const XpUiCommand* command, XpUiRect clip) {
                          const auto& c = *static_cast<Context*>(p);
                          c.renderer.drawUiText(*command, clip, c.text);
                        }};
  if (!xp_ui_boot_view(&layout, &metrics, &buffer, &scene)) return false;
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (display.usesBandPath()) {
    auto frame = makeUniqueNoThrow<ListBandPresentation>(renderer, scene);
    auto capture = [](void* p, ListBandPresentation& frame, const XpUiCommand& command, XpUiRect clip) {
      return frame.text(command, clip, static_cast<Context*>(p)->text);
    };
    if (!frame || !frame->prepare(paint, capture, true)) return false;
    if (use || detached) return ListBandPresentation::deliver(std::move(frame), use, owner, detached);
    if (!frame->install()) return false;
    renderer.displayBuffer();
    return true;
  }
#endif
  if (!renderer.drawUiScene(scene, &paint)) {
    LOG_ERR("RUI", "Cannot build XTC error scene");
    return false;
  }
  renderer.displayBuffer();
  return true;
}
}  // namespace

bool XtcReaderActivity::loadBook() {
  auto loadedXtc = makeUniqueNoThrow<Xtc>(bookPath, "/.crosspoint");
  if (!loadedXtc) {
    LOG_ERR("XTR", "Failed to allocate XTC object");
    return false;
  }
  if (!loadedXtc->load()) {
    LOG_ERR("XTR", "Failed to load XTC");
    return false;
  }
  xtc = std::move(loadedXtc);
  xtc->setupCacheDir();
  loadProgress();
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (auto* retry = retryState()) retry->committed = state.page;
#endif
  return true;
}

bool XtcReaderActivity::chapterMenu(XpXtcMenuPhase phase, XpXtcMenu& menu) {
  switch (phase) {
    case XP_XTC_MENU_PROBE:
      if (!xtc) return false;
      menu.input = ReaderUtils::inputServices(mappedInput);
      menu.width = renderer.getScreenWidth();
      menu.height = renderer.getScreenHeight();
      menu.gesture = SETTINGS.showReaderMenu;
      menu.touch_controls = SETTINGS.touchReaderControls;
      return true;
    case XP_XTC_MENU_BUTTONS:
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
      if ((mappedInput.wasReleased(MappedInputManager::Button::Confirm) ||
           mappedInput.wasReleased(MappedInputManager::Button::Back) || menu.touch_menu) &&
          retryPage())
        return true;
#endif
      menu.confirm = mappedInput.wasReleased(MappedInputManager::Button::Confirm);
      return false;
    case XP_XTC_MENU_ROWS: {
      if (!xtc->hasChapters()) return false;
      const auto chapters = xtc->getChapters();
      if (chapters.empty()) return false;
      if (menu.touch_menu) haptic_feedback::touchAction();
      menu.page = state.page;
      menu.rows = chapters.data();
      menu.count = chapters.size();
      return true;
    }
    case XP_XTC_MENU_OPEN:
      startActivityForResult(
          std::make_unique<XtcReaderChapterSelectionActivity>(renderer, mappedInput, xtc, menu.initial),
          [this](const ActivityResult& result) {
            if (!result.isCancelled) {
              state.page = std::get<PageResult>(result.data).page;
              requestUpdate();
            }
          });
      return true;
  }
  return false;
}

void XtcReaderActivity::applyInitialOrientation() { renderer.setOrientation(GfxRenderer::Orientation::Portrait); }

void XtcReaderActivity::renderBook() {
  if (!xtc) {
    return;
  }
  // The UC8253 defers the turn when both page preparations run out of memory.
  display.setReaderRefresh(true);
  const bool rendered = renderPage();  // cppcheck-suppress knownConditionTrueFalse
  display.setReaderRefresh(false);
  if (rendered) {  // cppcheck-suppress knownConditionTrueFalse
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
    if (auto* retry = retryState()) {
      ModelLock lock(*this);
      retry->committed = state.page;
    }
#endif
    saveProgress();
  }
}

XtcReaderActivity::StatusBarInfo XtcReaderActivity::getStatusBarInfo() const {
  const auto sb = SETTINGS.statusBarSpec();
  const int bookPageCount = static_cast<int>(xtc->getPageCount());
  const int bookPage = static_cast<int>(state.page) + 1;
  std::string title = sb.titleMode == CrossPointSettings::STATUS_BAR_TITLE::BOOK_TITLE ? xtc->getTitle() : "";

  if (!xtc->hasChapters()) {
    return StatusBarInfo{bookPage, bookPageCount, std::move(title)};
  }

  const auto& chapters = xtc->getChapters();
  const auto chapterIt = std::find_if(chapters.begin(), chapters.end(), [this](const XpXtcChapterRow& chapter) {
    return state.page >= chapter.start_page && state.page <= chapter.end_page;
  });

  if (chapterIt == chapters.end() || chapterIt->end_page < chapterIt->start_page) {
    return StatusBarInfo{bookPage, bookPageCount, std::move(title)};
  }

  if (sb.titleMode == CrossPointSettings::STATUS_BAR_TITLE::CHAPTER_TITLE) {
    title = chapterIt->name_len == 0 ? std::string(tr(STR_UNNAMED))
                                     : std::string(reinterpret_cast<const char*>(chapterIt->name), chapterIt->name_len);
  }

  return StatusBarInfo{static_cast<int>(state.page - chapterIt->start_page) + 1,
                       static_cast<int>(chapterIt->end_page - chapterIt->start_page) + 1, std::move(title)};
}

void XtcReaderActivity::renderStatusBarOverlay(GfxRenderer& renderer, const StatusBarOverlayPosition position) const {
  const auto sb = SETTINGS.statusBarSpec();
  const int statusBarHeight = UITheme::getInstance().getStatusBarHeight();
  int top, right, bottom, left;
  renderer.getOrientedViewableTRBL(&top, &right, &bottom, &left);
  const auto overlay = xp_ui_xtc_overlay(renderer.getScreenWidth(), renderer.getScreenHeight(), top, bottom,
                                         statusBarHeight, sb.xtcMode, position == StatusBarOverlayPosition::Top);
  if (!overlay.draw) return;
  if (overlay.clear.h > 0) renderer.fillRect(overlay.clear.x, overlay.clear.y, overlay.clear.w, overlay.clear.h, false);

  const int pageCount = static_cast<int>(xtc->getPageCount());
  const int displayPage = static_cast<int>(state.page) + 1;
  const float progress = pageCount > 0 ? (static_cast<float>(displayPage) * 100.0f) / pageCount : 0.0f;
  const auto pageInfo = getStatusBarInfo();
  GUI.drawStatusBar(renderer, progress, pageInfo.currentPage, pageInfo.pageCount, pageInfo.title,
                    overlay.padding_bottom);
}

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
struct XtcPresentation {
  ReaderActionLabels actions{};
  uint32_t page, generation;
  uint8_t orientation;
  bool status, error;
  XpEpubStatusFacts facts;
  XpEpubStatus value;
  XpUiXtcOverlay overlay;
};

namespace {
class XtcBandReader final : public XtcReaderActivity {
  Retry retry;
  Retry* retryState() override { return &retry; }
  XtcPresentation displayed{};
  XtcPresentation* displayedPage() override { return &displayed; }

 public:
  XtcBandReader(GfxRenderer& renderer, MappedInputManager& input, std::string&& path, bool fast)
      : XtcReaderActivity(renderer, input, std::move(path), fast) {}
  ~XtcBandReader() override { renderer.forgetDirectPresentation(this); }
};
}  // namespace

std::unique_ptr<XtcReaderActivity> XtcReaderActivity::create(GfxRenderer& renderer, MappedInputManager& input,
                                                             std::string path, bool fast) {
  if (display.usesBandPath()) {
    return makeUniqueNoThrow<XtcBandReader>(renderer, input, std::move(path), fast);
  }
  return makeUniqueNoThrow<XtcReaderActivity>(renderer, input, std::move(path), fast);
}

namespace {
bool paintXtcBand(const XpResidentXtc* page, const XpGlyphTarget& target, uint8_t pass) {
  memset(target.buffer, pass == 0 ? 0xff : 0, target.bufferLen);
  return xp_xtc_resident_paint(page, &target, pass);
}
using ResidentXtc = std::unique_ptr<XpResidentXtc, decltype(&xp_xtc_resident_drop)>;

ResidentXtc reopenXtcPage(const char* path, uint32_t index, uint8_t orientation, uint32_t expected,
                          bool current = false) {
  ResidentXtc page(nullptr, xp_xtc_resident_drop);
  auto source = makeUniqueNoThrow<xtc::XtcParser>();
  if (!source || source->open(path) != xtc::XtcError::OK) return page;
  uint32_t generation = orientation;
  page.reset(source->loadResidentPage(index, &generation));
  if (!current && generation != expected) page.reset();
  return page;
}

struct XtcStatusRows {
#if !XP_STRIP_RENDER && !defined(XP_APP_TEST)
  std::unique_ptr<XpFrozenXtcStatus, decltype(&xp_xtc_frozen_status_drop)> mask{nullptr, xp_xtc_frozen_status_drop};
  bool prepare(const XtcPresentation& p, const XpPageTarget& target) {
    if (!p.status || mask) return true;
    mask.reset(xp_xtc_status_reproduce(&p.facts, &p.value, &p.overlay, &target));
    return mask != nullptr;
  }
  void overlay(const XpGlyphTarget& t) const {
    if (mask) xp_xtc_frozen_status_overlay(mask.get(), &t);
  }
  void reset() { mask.reset(); }
#else
  bool prepare(const XtcPresentation& p, const XpPageTarget&) { return !p.status; }
  void overlay(const XpGlyphTarget&) const {}
  void reset() {}
#endif
};

// Font work borrows the renderer under its mutex. A detached request keeps only private status ink.
struct DetachedXtc {
  std::unique_ptr<char[]> path;
  XpPageTarget target{};
  XtcPresentation displayed{};
  std::unique_ptr<uint8_t[]> title;
  XtcStatusRows status;
  ResidentXtc page{nullptr, xp_xtc_resident_drop};
  std::unique_ptr<uint8_t[]> scratch;

  bool allowChangedSource = false;
  static bool prepare(void* raw) {
    auto& self = *static_cast<DetachedXtc*>(raw);
    if (self.page && self.scratch) return true;
    self.page = reopenXtcPage(self.path.get(), self.displayed.page, self.displayed.orientation,
                              self.displayed.generation, self.allowChangedSource);
    if (!self.page) return false;
    if (!self.status.prepare(self.displayed, self.target)) return false;
    self.scratch = makeUniqueNoThrow<uint8_t[]>(residentpanel::stride() * DetachedRows::bandHeight);
    return self.scratch != nullptr;
  }
  static const uint8_t* band(void* raw, int y, int rows) {
    auto& self = *static_cast<DetachedXtc*>(raw);
    auto t = self.target.glyphs;
    t.buffer = self.scratch.get();
    t.bufferLen = rows * residentpanel::stride();
    t.originY = y;
    t.rows = rows;
    if (!paintXtcBand(self.page.get(), t, 0)) abort();
    self.status.overlay(t);
    return t.buffer;
  }
  static bool capture(DetachedRows& out, const std::string& name, const XtcPresentation& displayed,
                      const GfxRenderer& renderer) {
    auto self = makeUniqueNoThrow<DetachedXtc>();
    if (!self) return false;
    renderer.pageTarget(self->target, false);
    auto& t = self->target.glyphs;
    if (t.width != residentpanel::width() || t.height != residentpanel::height() ||
        t.stride != residentpanel::stride() || t.strip || t.plane != GfxRenderer::BW || t.scanning)
      return false;
    t.buffer = nullptr;
    t.strip = 1;
    self->path = makeUniqueNoThrow<char[]>(name.size() + 1);
    if (!self->path) return false;
    memcpy(self->path.get(), name.c_str(), name.size() + 1);
    self->displayed = displayed;
    self->allowChangedSource = out.allowChangedSource;
    t.orientation = displayed.orientation;
    if (displayed.status && displayed.value.title.len) {
      const auto n = displayed.value.title.len;
      self->title = makeUniqueNoThrow<uint8_t[]>(n + 1);
      if (!self->title) return false;
      memcpy(self->title.get(), displayed.value.title.data, n);
      self->displayed.value.title.data = self->title.get();
    }
    if (!self->status.prepare(self->displayed, self->target)) return false;
    static constexpr DetachedRows::Operations ops{band, [](void* p) { delete static_cast<DetachedXtc*>(p); }, prepare,
                                                  [](void* p) {
                                                    auto& source = *static_cast<DetachedXtc*>(p);
                                                    source.status.reset();
                                                    source.page.reset();
                                                    source.scratch.reset();
                                                  }};
    out.adopt(self.release(), ops);
    return true;
  }
};

}  // namespace

bool XtcReaderActivity::replayPage(void* raw, PresentationSource::Use use, void* context, DetachedRows* detached,
                                   bool repeat) {
  auto& self = *static_cast<XtcReaderActivity*>(raw);
  const auto* presentation = self.displayedPage();
  if (!presentation) return false;
  auto remember = [](void* owner, const ReaderActionLabels& actions) {
    static_cast<XtcReaderActivity*>(owner)->displayedPage()->actions = actions;
    return true;
  };
  return ReaderActionPresentation::replay(self.renderer, {raw, replayPage}, replayBarePage, presentation->actions,
                                          remember, use, context, detached, repeat);
}

bool XtcReaderActivity::replayBarePage(void* raw, PresentationSource::Use use, void* context, DetachedRows* detached,
                                       bool) {
  auto& self = *static_cast<XtcReaderActivity*>(raw);
  const auto& saved = *self.displayedPage();
  if (saved.error) return drawPageError(self.renderer, tr(STR_PAGE_LOAD_ERROR), use, context, detached);
  if (detached) return DetachedXtc::capture(*detached, self.bookPath, saved, self.renderer);
  struct Raster {
    ResidentXtc page;
    XtcStatusRows status;
    explicit Raster(ResidentXtc page) : page(std::move(page)) {}
  };
  auto page = reopenXtcPage(self.bookPath.c_str(), saved.page, saved.orientation, saved.generation);
  if (!page) return false;
  Raster raster(std::move(page));
  XpPageTarget target{};
  self.renderer.pageTarget(target, false);
  if (target.glyphs.orientation != saved.orientation || !raster.status.prepare(saved, target)) return false;
  auto frame = makeUniqueNoThrow<ListBandPresentation>(self.renderer, XpUiScene{});
  if (!frame || !frame->prepareRaster(
                    [](void* raw, const XpGlyphTarget& target) {
                      auto& r = *static_cast<Raster*>(raw);
                      if (!paintXtcBand(r.page.get(), target, 0)) return false;
                      r.status.overlay(target);
                      return true;
                    },
                    &raster, nullptr))
    return false;
  return ListBandPresentation::deliver(std::move(frame), use, context, nullptr);
}

[[gnu::noinline]] XtcReaderActivity::PageRenderResult XtcReaderActivity::renderResidentPage() {
  const auto depth = xtc->getBitDepth();
  const bool visibleStatus = depth == 1 && SETTINGS.statusBarSpec().xtcMode != CrossPointSettings::XTC_STATUS_BAR_HIDE;
  auto* presentation = displayedPage();
  uint32_t generation = renderer.getOrientation();
  std::unique_ptr<XpResidentXtc, decltype(&xp_xtc_resident_drop)> page(
      xtc->loadResidentPage(state.page, presentation ? &generation : nullptr), xp_xtc_resident_drop);
  if (!page) {
    return xtc->getLastError() == xtc::XtcError::MEMORY_ERROR ? PageRenderResult::Memory : PageRenderResult::Unreadable;
  }
#if !XP_STRIP_RENDER && !defined(XP_APP_TEST)
  XpEpubStatusFacts facts{};
  XpEpubStatus value{};
  XpUiXtcOverlay overlay{};
  std::unique_ptr<XpXtcStatus, decltype(&xp_xtc_status_drop)> status(nullptr, xp_xtc_status_drop);
  if (visibleStatus) {
    const auto sb = SETTINGS.statusBarSpec();
    int top, right, bottom, left;
    renderer.getOrientedViewableTRBL(&top, &right, &bottom, &left);
    overlay = xp_ui_xtc_overlay(renderer.getScreenWidth(), renderer.getScreenHeight(), top, bottom,
                                UITheme::getInstance().getStatusBarHeight(), sb.xtcMode,
                                sb.xtcMode == CrossPointSettings::XTC_STATUS_BAR_TOP);
    if (overlay.draw) {
      const int count = static_cast<int>(xtc->getPageCount());
      const int bookPage = static_cast<int>(state.page) + 1;

      value.page = bookPage;
      value.pages = count;
      value.book_progress = count ? static_cast<float>(bookPage) * 100.0f / count : 0.0f;
      std::string_view title;
      if (xtc->hasChapters()) {
        const auto chapters = xtc->getChapters();
        for (const auto& chapter : chapters) {
          if (state.page < chapter.start_page || state.page > chapter.end_page) continue;
          value.page = static_cast<int>(state.page - chapter.start_page) + 1;
          value.pages = static_cast<int>(chapter.end_page - chapter.start_page) + 1;
          if (sb.titleMode == CrossPointSettings::STATUS_BAR_TITLE::CHAPTER_TITLE) {
            title = chapter.name_len ? std::string_view(reinterpret_cast<const char*>(chapter.name), chapter.name_len)
                                     : std::string_view(tr(STR_UNNAMED));
          }
          break;
        }
      }
      if (sb.titleMode == CrossPointSettings::STATUS_BAR_TITLE::BOOK_TITLE) title = xtc->residentTitle();
      value.title = {reinterpret_cast<const uint8_t*>(title.data()), title.size()};
      status.reset(xp_xtc_status_prepare(&facts, &value, &overlay));
      if (!status) return PageRenderResult::Memory;
    }
  }
#else
  if (visibleStatus) return PageRenderResult::Memory;
#endif
  struct Paint {
    const XpResidentXtc* page;
#if !XP_STRIP_RENDER && !defined(XP_APP_TEST)
    const XpXtcStatus* status = nullptr;
#endif
  } paint{page.get()};
  ResidentImageFrame frame(
      renderer,
      [](void* p, const XpGlyphTarget& t, uint8_t pass) {
        const auto& ctx = *static_cast<Paint*>(p);
        if (!paintXtcBand(ctx.page, t, pass)) return false;
#if !XP_STRIP_RENDER && !defined(XP_APP_TEST)
        if (ctx.status) xp_xtc_status_overlay(ctx.status, &t);
#endif
        return true;
      },
      &paint);
  if (!frame.install(display.isInverted())) {
    LOG_DBG("XTR", "Band refusal: source-install");
    return PageRenderResult::Memory;
  }
#if !XP_STRIP_RENDER && !defined(XP_APP_TEST)
  if (status) {
    if (facts.show_battery) {
      facts.battery_percent = powerManager.getBatteryPercentage();
      facts.charging = gpio.isUsbConnected();
    }
    facts.clock_valid = facts.clock_mode && facts.clock_available &&
                        halClock.formatTime(reinterpret_cast<char*>(facts.clock), sizeof(facts.clock), facts.clock_12h);
    xp_xtc_status_commit(status.get(), &facts);
    paint.status = status.get();
    frame.repaintFirstBand();
  }
#endif
  if (depth == 2) {
    if (renderRefreshCounter() <= 1) {
      renderer.displayBuffer(HalDisplay::HALF_REFRESH);
      renderer.preconditionGrayscale();
      renderRefreshCounter() = SETTINGS.getRefreshFrequency();
    } else {
      renderer.displayGrayscaleBase(HalDisplay::FAST_REFRESH);
      --renderRefreshCounter();
    }
    frame.setPass(1);
    renderer.copyGrayscaleLsbBuffers();
    frame.setPass(2);
    renderer.copyGrayscaleMsbBuffers();
    renderer.displayGrayBuffer();
    frame.setPass(0);
    renderer.cleanupGrayscaleWithFrameBuffer();
    LOG_DBG("XTR", "Rendered page %lu/%lu (2-bit grayscale)", state.page + 1, xtc->getPageCount());
  } else {
    int counter = renderRefreshCounter();
    ReaderUtils::displayWithRefreshCycle(renderer, counter);
    renderRefreshCounter() = counter;
    LOG_DBG("XTR", "Rendered page %lu/%lu (%u-bit)", state.page + 1, xtc->getPageCount(), depth);
  }
  if (presentation) {
    presentation->actions = {};
    presentation->error = false;
    presentation->page = state.page;
    presentation->generation = generation;
    presentation->orientation = renderer.getOrientation();
    presentation->status = false;
#if !XP_STRIP_RENDER && !defined(XP_APP_TEST)
    if (status) {
      presentation->status = true;
      presentation->value = value;
      presentation->facts = facts;
      presentation->overlay = overlay;
    }
#endif
    renderer.publishPresentation(this, replayPage);
  }
  markPageRendered();
  return PageRenderResult::Drawn;
}
#endif

bool XtcReaderActivity::renderPage() {
  const uint16_t pageWidth = xtc->getPageWidth();
  const uint16_t pageHeight = xtc->getPageHeight();
  const uint8_t bitDepth = xtc->getBitDepth();
  const size_t pageBufferSize = bitDepth == 2 ? pageWidth * ((static_cast<size_t>(pageHeight) + 7) / 8) * 2
                                              : ((static_cast<size_t>(pageWidth) + 7) / 8) * pageHeight;
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (display.usesBandPath()) {
    for (int attempt = 0; attempt != 2; ++attempt) {
      const auto result = renderResidentPage();
      if (result == PageRenderResult::Drawn) return true;
      if (result == PageRenderResult::Unreadable && drawPageError(renderer, tr(STR_PAGE_LOAD_ERROR))) {
        if (auto* saved = displayedPage()) {
          saved->actions = {};
          saved->error = true;
          renderer.publishPresentation(this, replayPage);
        }
        return true;
      }
      if (!attempt) {
        if (auto* fonts = renderer.getFontCacheManager()) fonts->releaseSdFontCaches();
      }
    }
    ModelLock lock(*this);
    auto* retry = retryState();
    if (retry) {
      retry->requested = state.page;
      state.page = retry->committed;
    }
    return false;
  }
#endif
  uint8_t* pageBuffer = static_cast<uint8_t*>(malloc(pageBufferSize));
  if (!pageBuffer) {
    LOG_ERR("XTR", "Failed to allocate page buffer (%lu bytes)", pageBufferSize);
    drawPageError(renderer, tr(STR_MEMORY_ERROR));
    return true;
  }

  size_t bytesRead = xtc->loadPage(state.page, pageBuffer, pageBufferSize);
  if (bytesRead == 0) {
    LOG_ERR("XTR", "Failed to load page %lu: bufferSize=%lu bitDepth=%u error=%s", state.page, pageBufferSize, bitDepth,
            xtc::errorToString(xtc->getLastError()));
    free(pageBuffer);
    drawPageError(renderer, tr(STR_PAGE_LOAD_ERROR));
    return true;
  }

  renderer.clearScreen();

  const auto drawPage = [&](const uint8_t pass) {
    if (drawPagePixels(renderer, pageBuffer, pageBufferSize, pageWidth, pageHeight, bitDepth, pass)) return true;
    LOG_ERR("XTR", "Invalid XTC page paint target");
    return false;
  };
  if (bitDepth == 2) {
    if (!drawPage(0)) {
      free(pageBuffer);
      return true;
    }

    if (renderRefreshCounter() <= 1) {
      // Periodic ghost cleanup: scrub via the normal path, then run the
      // settle flavor of the grayscale base pass (DTM planes are equal after
      // the display sync, so only the gentle reinforcement cells fire).
      // Combined-base panels (Paper Mono) instead defer the base so the gray
      // planes below join it in one waveform.
      if (renderer.grayscaleCapabilities().base == HalDisplay::GrayscaleBase::Combined) {
        renderer.displayGrayscaleBase(HalDisplay::HALF_REFRESH);
      } else {
        renderer.displayBuffer(HalDisplay::HALF_REFRESH);
        renderer.preconditionGrayscale();
      }
      renderRefreshCounter() = SETTINGS.getRefreshFrequency();
    } else {
      renderer.displayGrayscaleBase(HalDisplay::FAST_REFRESH);
      renderRefreshCounter()--;
    }

    renderer.clearScreen(0x00);
    if (!drawPage(1)) {
      free(pageBuffer);
      return true;
    }
    renderer.copyGrayscaleLsbBuffers();

    renderer.clearScreen(0x00);
    if (!drawPage(2)) {
      free(pageBuffer);
      return true;
    }
    renderer.copyGrayscaleMsbBuffers();

    renderer.displayGrayBuffer();

    renderer.clearScreen();
    if (!drawPage(0)) {
      free(pageBuffer);
      return true;
    }

    renderer.cleanupGrayscaleWithFrameBuffer();

    free(pageBuffer);

    LOG_DBG("XTR", "Rendered page %lu/%lu (2-bit grayscale)", state.page + 1, xtc->getPageCount());
    markPageRendered();
    return true;
  } else {
    if (!drawPage(0)) {
      free(pageBuffer);
      return true;
    }
  }

  free(pageBuffer);

  if (SETTINGS.statusBarSpec().xtcMode == CrossPointSettings::XTC_STATUS_BAR_MODE::XTC_STATUS_BAR_TOP) {
    renderStatusBarOverlay(renderer, StatusBarOverlayPosition::Top);
  } else {
    renderStatusBarOverlay(renderer, StatusBarOverlayPosition::Bottom);
  }

  int counter = renderRefreshCounter();
  ReaderUtils::displayWithRefreshCycle(renderer, counter);
  renderRefreshCounter() = counter;

  LOG_DBG("XTR", "Rendered page %lu/%lu (%u-bit)", state.page + 1, xtc->getPageCount(), bitDepth);
  markPageRendered();
  return true;
}

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
bool XtcReaderActivity::retryPage() {
  auto* retry = retryState();
  if (!retry) return false;
  ModelLock lock(*this);
  if (!retry->requested) return false;
  state.page = *retry->requested;
  retry->requested.reset();
  return true;
}
#endif

bool XtcReaderActivity::pageTurn(bool isForward) {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (retryPage()) return true;
#endif
  return xtc && xp_ui_xtc_turn(&state, xtc->getPageCount(), isForward ? 1 : -1, false);
}

bool XtcReaderActivity::skipPages(int amount) {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (retryPage()) return true;
#endif
  return xtc && xp_ui_xtc_turn(&state, xtc->getPageCount(), amount, true);
}

bool XtcReaderActivity::isAtEndOfBook() const { return xtc && state.page >= xtc->getPageCount(); }

void XtcReaderActivity::onReturnFromEndOfBook() { xp_ui_xtc_restore(&state, xtc ? xtc->getPageCount() : 0, true); }

void XtcReaderActivity::saveProgress() const {
  if (!xtc) return;
  uint8_t data[4];
  data[0] = state.page & 0xFF;
  data[1] = (state.page >> 8) & 0xFF;
  data[2] = (state.page >> 16) & 0xFF;
  data[3] = (state.page >> 24) & 0xFF;
  if (!ProgressFile::writeAtomic(xtc->getCachePath(), data, sizeof(data))) {
    LOG_ERR("XTC", "Failed to save progress: page %lu", state.page);
  }
}

void XtcReaderActivity::loadProgress() {
  if (!xtc) return;
  HalFile f;
  if (Storage.openFileForRead("XTC", xtc->getCachePath() + "/progress.bin", f)) {
    uint8_t data[4];
    if (f.read(data, 4) == 4) {
      state.page = data[0] | (data[1] << 8) | (data[2] << 16) | (data[3] << 24);
      xp_ui_xtc_restore(&state, xtc->getPageCount(), false);
      LOG_DBG("XTC", "Loaded progress: page %lu/%lu", state.page + 1, xtc->getPageCount());
    }
  }
}

ScreenshotInfo XtcReaderActivity::getScreenshotInfo() const {
  ScreenshotInfo info;
  info.readerType = ScreenshotInfo::ReaderType::Xtc;
  if (xtc) {
    const std::string t = xtc->getTitle();
    snprintf(info.title, sizeof(info.title), "%s", t.c_str());
    const uint32_t pageCount = xtc->getPageCount();
    info.totalPages = pageCount;
    uint32_t clampedPage = (pageCount > 0 && state.page >= pageCount) ? pageCount - 1 : state.page;
    info.progressPercent = pageCount > 0 ? xtc->calculateProgress(clampedPage) : 0;
    info.endProgressPercent = info.progressPercent;
    info.currentPage = static_cast<int>(clampedPage) + 1;
  } else {
    info.currentPage = state.page + 1;
  }
  return info;
}
