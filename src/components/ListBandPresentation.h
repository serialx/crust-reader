#pragma once

#include <GfxRenderer.h>

#if (FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3) || defined(XP_HOME_BAND_TEST)
#include <PresentationSource.h>
#include <xp_display.h>

#include <climits>
#include <memory>
#include <optional>
#include <span>

#include "components/themes/BaseTheme.h"
#ifndef XP_HOME_BAND_TEST
#include "MappedInputManager.h"
#endif

// Resolve text and resources once, then replay the recorded operations for each panel band.
namespace freeink {
struct Icon;
}
struct StatusPreviewSample;
struct XpChapterCuts;
class SavedOptionDialog;
// Only the existing command array survives publication. The working copy dies
// before the render lock is released, including on scene or binding failure.
class RowCuts {
  struct Cut {
    uint32_t handle;
    int16_t width;
    uint16_t first, second;
    bool hidden;
    uint8_t height;
    void wrap(GfxRenderer& renderer, const char* value, int font, uint8_t bold);
  };
  static constexpr uint16_t ELLIPSIS = 0x8000;
  // More rows use the ordinary layout. No entry outlives this update.
  Cut rows[12];
  int font = 0;
  uint32_t generation = fontTableGeneration.load(std::memory_order_acquire);
  XpUiRect hiddenRect{}, hiddenClip{};
  // Small fields last: the working copy shares a deep frame with the list bindings.
  uint8_t count = 0;
  uint8_t style = 0;
  bool valid = true;
  Cut* find(uint32_t handle);
  static bool label(const XpUiCommand& c);

 public:
  static int measure(GfxRenderer& renderer, RowCuts* cuts, uint32_t handle, const char* text, int font, uint8_t bold,
                     uint8_t lines, int16_t width);
  void read(const XpUiCommand* commands, unsigned length);
  bool has(uint32_t handle) { return find(handle) != nullptr; }
  void forget(uint32_t handle);
  void invalidate() { valid = false; }
  int height(uint32_t handle, int id, uint8_t bold, int16_t width);
  bool paint(GfxRenderer& renderer, const XpUiCommand& c, XpUiRect clip, const char* value);
  void save(XpUiCommand* commands, unsigned length) const;
};

// Start before row measurement. Binding consumes the scope, including on failure.
class UiPlanMetrics {
  const XpLoadedFonts* fonts;

 public:
  explicit UiPlanMetrics(const XpLoadedFonts* owner) : fonts(owner && xp_font_files_begin(owner) ? owner : nullptr) {}
  bool active() const { return fonts != nullptr; }
  void measureSpace(int font, uint8_t styles = 1) const {
    if (fonts) xp_font_screen_page_pixels(fonts, font, " ", styles);
  }
  static std::unique_ptr<char[]> fitTitle(const GfxRenderer& renderer, int font, const char* text, int width,
                                          uint8_t style);
  ~UiPlanMetrics() {
    if (fonts) xp_font_files_cancel(fonts);
  }
  UiPlanMetrics(const UiPlanMetrics&) = delete;
  UiPlanMetrics& operator=(const UiPlanMetrics&) = delete;
};

class ListBandPresentation {
 public:
  using Paint = void (*)(void*, const XpGlyphTarget*, const XpUiCommand*, XpUiRect);
  using Release = void (*)(void*);
  using Freeze = bool (*)(void*, ListBandPresentation&, const XpUiCommand&, XpUiRect);

  ListBandPresentation(GfxRenderer& renderer, const XpUiScene& scene, bool invert = false);
  ~ListBandPresentation();
  ListBandPresentation(const ListBandPresentation&) = delete;
  ListBandPresentation& operator=(const ListBandPresentation&) = delete;
  bool releaseDetachedRows(DetachedRows& rows);
  static bool deliver(std::unique_ptr<ListBandPresentation> frame, PresentationSource::Use use, void* context,
                      DetachedRows* serial);
  bool prepare(const XpUiPaint& source, Freeze freeze, bool allowOutputInversion = false);
  bool collect(const XpUiPaint& source, bool allowOutputInversion = false);
  const XpUiCommand* collectedResource(uint32_t handle) const;
  bool freezeResources(Freeze freeze, void* owner);
  // Resolve the leaf under its scene clip while its owner is live.
  bool stamp(Paint paint, void* owner, const XpUiCommand& command, XpUiRect clip, Release release = nullptr);
  // Narrows a scene clip for a leaf whose paint never leaves its command rectangle.
  static XpUiRect inside(XpUiRect clip, XpUiRect rect);
  bool qrModules(XpUiRect bounds, XpUiRect clip, const uint8_t* bits, size_t bytes, uint8_t modules);
  size_t planBytes() const;
  XpUiPlan* recordingList() const { return listPlan.get(); }
  XpUiCommand* homeTitle = nullptr;
  XpChapterCuts* chapterCuts = nullptr;
#ifndef XP_HOME_BAND_TEST
  bool nativePage(std::span<const uint8_t> data, int font, int x, int y, XpUiRect clip);
  bool footer(const XpUiCommand& command, XpUiRect clip, MappedInputManager::Labels labels);
  struct Popup {
    enum class Kind : uint8_t { Empty, Message, Progress, Options, ReaderDialog, SavedOptions, SavedReaderDialog };
    union {
      const char* message = nullptr;
      const OptionPopup* options;
      const Rect* progressBounds;
      const SavedOptionDialog* saved;
    };
    int16_t value = INT16_MIN;
    Kind kind = Kind::Empty;
  };
  struct Receipt {
    PresentationSource source;
    HeaderSample status;
    uint32_t pixelDigest;
    uint16_t commands;
    bool operationDigest : 1 = false;
    bool listWindows : 1 = false;
    mutable Popup popups[2]{};
    // A popup replaces the progress window's outside-pixel signature.
    mutable uint32_t popupOrOutsideDigest = 0;
  };
#if FREEINK_BAND_ONLY
  static uint32_t previousProgress(const GfxRenderer& renderer, const Receipt& receipt);
  bool progressWindow(XpUiRect region, uint32_t previous);
#endif
  using Raster = bool (*)(void*, const XpGlyphTarget&);
  bool prepareRaster(Raster paint, void* owner, Release release, uint8_t* sharedStrip = nullptr);
  enum class WindowScreen : uint8_t { None, PopupUnderlay, List, Keyboard, ReaderMenu, Popup, Toolbar };
  bool listWindow(WindowScreen screen, void* history = nullptr);
  uint32_t homePlanSignature() const;
  void homeWindow(void* history);

  bool prepareWhite();
#if !FREEINK_BAND_ONLY
  static bool showWhitePopup(GfxRenderer&, const PopupRequest&);
#endif
  bool prepareOverlay(Raster underlay, void* owner, XpUiPaint bindings, Release release = nullptr);
  void record(Receipt& value, RowCuts* cuts = nullptr) {
    recording = &value;
    rowCuts = cuts;
  }
  void replay(const Receipt& value, bool publish = true) {
    original = &value;
    publishPopup = publish;
  }
  bool reproducesOriginal();
  PresentationSource* publishRecord();
  static bool take(PresentationRows& rows);
  static bool sendPopup(ListBandPresentation* taken, const PopupRequest& request);
  static bool lend(ListBandPresentation* taken, PresentationSource::Use use, void* context);
  static bool finish(DetachedRows& rows);
  const HeaderSample* savedHeader() const { return original ? &original->status : nullptr; }
  bool prepareOption(const Popup& popup);
  // Record one more label above the raster, each in its own plan. INT16_MIN draws no progress bar.
  bool addMessage(const char* message, int16_t value) {
    Popup label{};
    label.kind = Popup::Kind::Message;
    label.message = message;
    label.value = value;
    if (!capturePopup(label, popupCount)) return false;
    ++popupCount;
    return true;
  }
  const uint8_t* preparedBand(int first, int rows) { return paintRows(strip(), first, rows) ? strip() : nullptr; }
  bool deferBaseline(HalDisplay::DeferredBaseline*);
  bool prepareReaderDialog(const OptionPopup& popup);
  bool prepareSavedReaderDialog(const SavedOptionDialog& popup, int selection);
  void accountUnderlay(size_t bytes) { underlayPlanBytes = bytes < 24 * 1024 ? bytes : 24 * 1024; }
  bool prepareOverlay(Raster paint, ListBandPresentation* owner, XpUiPaint bindings, Release release) {
    hasActionUnderlay = true;
    accountUnderlay(owner->planBytes());
    return prepareOverlay(paint, static_cast<void*>(owner), bindings, release);
  }
  void useDetachedUnderlay(const DetachedRows& page);
  uint8_t* redrawRasterStrip() const { return strip(); }
  bool presentMessage(const char* message);
#endif
  XpUiPreviewDraw preview{};
#ifndef XP_HOME_BAND_TEST
  bool statusPreview(const XpUiCommand&, XpUiRect, int captionPadding, StatusPreviewSample* capture);
  void sampleStatus();
#endif
  bool screenHeader(const XpUiCommand&, XpUiRect, const char* title, const char* trailing, bool back,
                    const freeink::Icon* actionIcon = nullptr, const HeaderSample* frozen = nullptr,
                    bool themeRect = false);
  const HeaderSample& headerSample();
  bool captureHeader(Paint paint, void* owner, const XpUiCommand& command, XpUiRect clip, Release release = nullptr);
  enum class PopupUnderlay : uint8_t { Standard, StatusDigits, Bookmarks, Settings };
  PopupUnderlay popupUnderlay = PopupUnderlay::Standard;
  void includeHeaderMetrics();
  bool pageFontPixels(int font, const char* text, uint8_t styles);
  bool text(const XpUiCommand& command, XpUiRect clip, const char* value);
  bool paintRows(uint8_t* dest, int first, int rows);
  bool install(bool replacePendingBaseline = false);
  unsigned bands() const { return calls; }

 private:
  struct Frozen;
  GfxRenderer& renderer;
  XpUiScene scene;
  RowCuts* rowCuts = nullptr;
  XpGlyphTarget target{};
  XpDisplayHomeSource homeSource{};
  XpUiPaint resources{};
  std::unique_ptr<uint8_t[]> scratch;
  uint8_t* borrowedStrip = nullptr;
  uint8_t* strip() const { return borrowedStrip ? borrowedStrip : scratch.get(); }
  uint16_t completedRows = 0;
#ifndef XP_HOME_BAND_TEST
  bool publishPopup = true;
  bool popupsDeferred : 1 = false;
  bool taken : 1 = false;  // The visitor owns this frame now.
#endif
  unsigned calls = 0;

  std::optional<HeaderSample> sampledHeader;
  uint32_t fontGeneration = 0;
  bool complete = false, installed = false;
  const bool invert;
  bool wireInverted = false;
#ifndef XP_HOME_BAND_TEST
  void setWindow(WindowScreen screen, void* history, const XpUiPlan* plan, uint32_t underlay = 0);
  const DetachedRows* detachedUnderlay = nullptr;
  Raster raster = nullptr;
  void* rasterOwner = nullptr;
  Release releaseRaster = nullptr;
  Receipt* recording = nullptr;
  const Receipt* original = nullptr;
#endif
  uint16_t underlayPlanBytes = 0;
  uint8_t planCapacity = 0;
  bool hasActionUnderlay = false;
  struct DropPlan {
    void operator()(XpUiPlan* plan) const { xp_ui_plan_drop(plan); }
  };
  using OwnedPlan = std::unique_ptr<XpUiPlan, DropPlan>;
  OwnedPlan listPlan;
  bool recordList(Freeze freeze, void* owner);
  std::unique_ptr<OwnedPlan[]> popupPlans;
  unsigned popupCount = 0;
  void lendRows(PresentationSource::Use use, void* context);
#ifndef XP_HOME_BAND_TEST
  bool reservePopupPlans(unsigned length);
  bool capturePopup(const Popup& popup, unsigned index);
  static bool popup(void* owner, const PopupRequest& request);
  static const DetachedRows::Operations WITHOUT_POPUPS;
  // Only the receipt of a published list stays when its route returns.
  bool outlivesRoute() const { return original && publishPopup && !raster; }
  bool restorePopups();
  bool submitPopup(const PopupRequest& request);
  bool checkPixels(uint32_t expected);
  bool operationSignature(uint32_t& value) const;
  // Popup count of the last checkPixels() that painted and matched every band; UINT_MAX if none.
  unsigned checkedPopups = UINT_MAX;
#endif
  static uint32_t feed(void*, uint8_t*, uint16_t, uint16_t);
};
#endif
