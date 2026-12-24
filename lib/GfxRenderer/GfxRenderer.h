#pragma once
#include <xp_ui.h>
#define XP_NATIVE_TEXT_MEASUREMENT 1

#include <EpdFontFamily.h>
#include <FontTableGeneration.h>
#include <HalDisplay.h>
#if (defined(XP_FBF_COMPARE) && XP_FBF_COMPARE) || (FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3)
#define XP_UI_PREPARED_TEXT 1
#else
#define XP_UI_PREPARED_TEXT 0
#endif
#include <xp_ffi.h>

namespace BidiUtils {
// Paragraph base direction for the Unicode BiDi algorithm (UAX#9).
// AUTO: scan text for first strong directional character (P2/P3 rules)
// LTR:  force left-to-right paragraph embedding level
// RTL:  force right-to-left paragraph embedding level
enum class BidiBaseDir : signed char { AUTO = -1, LTR = 0, RTL = 1 };
}  // namespace BidiUtils

class FontCacheManager;
class PreparedScreenText;
class SdCardFont;
class TtfEpdFont;

#include <xp_page_paint.h>

#include <array>
#include <cstring>
#include <map>
#include <string>
#include <vector>

#include "Bitmap.h"
#include "FontRegistry.h"
#include "FontVariantProvider.h"

// Color representation: uint8_t mapped to 4x4 Bayer matrix dithering levels
// 0 = transparent, 1-16 = gray levels (white to black)
enum Color : uint8_t { Clear = 0x00, White = 0x01, LightGray = 0x05, DarkGray = 0x0A, Black = 0x10 };

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <PresentationSource.h>
#endif

class GfxRenderer {
  friend class PreparedUiLabel;
  friend uint8_t xp_native_sd_font_load(void*, int32_t);
#if defined(XP_APP_TEST) || XP_UI_PREPARED_TEXT
  friend class PreparedScreenText;
  mutable PreparedScreenText* preparedText = nullptr;
#endif

 public:
#if (FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3) || defined(XP_HOME_BAND_TEST)
  class RecordScope;
#endif
  enum RenderMode { BW, GRAYSCALE_LSB, GRAYSCALE_MSB };

  // Logical screen orientation from the perspective of callers
  enum Orientation {
    Portrait,                  // 480x800 logical coordinates (current default)
    LandscapeClockwise,        // 800x480 logical coordinates, rotated 180° (swap top/bottom)
    PortraitInverted,          // 480x800 logical coordinates, inverted
    LandscapeCounterClockwise  // 800x480 logical coordinates, native panel orientation
  };

 private:
  static constexpr size_t BW_BUFFER_CHUNK_SIZE = 8000;  // 8KB chunks to allow for non-contiguous memory

  HalDisplay& display;
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  RenderMode renderMode : 8;
  Orientation orientation : 8;
  mutable bool absoluteGrayPlanes = false;
  bool fadingFix = false;
  mutable bool promotedRefreshPending_ = false;
  mutable bool _stripActive = false;
#if FREEINK_UC8253_RESIDENT_ONLY
  bool buildOwnsDisplay = false;
#endif
  mutable const PresentationSource* lastSource = nullptr;
  mutable OwnedPresentation* navigationOrigin_ = nullptr;
#else
  RenderMode renderMode;
  mutable bool absoluteGrayPlanes = false;
  Orientation orientation;
  bool fadingFix = false;
#endif
#if FREEINK_BAND_ONLY
  static constexpr uint8_t* frameBuffer = nullptr;
#else
  uint8_t* frameBuffer = nullptr;
#endif
  uint32_t frameBufferLoans = 0;
  uint16_t panelWidth = HalDisplay::DISPLAY_WIDTH;
  uint16_t panelHeight = HalDisplay::DISPLAY_HEIGHT;
  uint16_t panelWidthBytes = HalDisplay::DISPLAY_WIDTH_BYTES;
#if !(FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3)
  uint32_t frameBufferSize = HalDisplay::BUFFER_SIZE;
#endif
#if !FREEINK_BAND_ONLY
  std::vector<uint8_t*> bwBufferChunks;
#endif
  FontRegistry fontMap;
#ifdef XP_APP_TEST
  // Native oracle faces are separate from the shipping Rust SD owner.
  mutable std::map<int, SdCardFont*> sdCardFonts_;
  mutable std::map<int, uint16_t> sdCardFontScales_;
#endif
  // Native vector map exists only for historical host oracles.
#ifdef XP_APP_TEST
  mutable std::map<int, TtfEpdFont*> ttfFonts_;
#endif

  // Mutable because drawText() is const but needs to delegate scan-mode
  // recording to the (non-const) FontCacheManager. Same pragmatic compromise
  // as before, concentrated in a single pointer instead of four fields.
  mutable FontCacheManager* fontCacheManager_ = nullptr;

  // One-shot refresh promotion (see promoteNextRefresh). Mutable because
  // the display entry points are const but must consume the flag.
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  mutable PresentationSource directSource{};
#else
  mutable bool promotedRefreshPending_ = false;
#endif
  mutable HalDisplay::RefreshMode promotedRefresh_ = HalDisplay::FAST_REFRESH;
  // Swap in (and clear) the promoted mode, if one is pending.
  HalDisplay::RefreshMode applyPromotedRefresh(HalDisplay::RefreshMode refreshMode) const;

  // Tiled grayscale strip target. When active, drawPixel()/clearScreen()
  // operate on a caller-owned scratch holding one horizontal band of physical
  // rows [_stripY0, _stripY0 + _stripRows) (panelWidthBytes wide) instead of
  // the shared framebuffer, clipping pixels outside the band. Lets grayscale
  // planes render band-by-band straight to the controller without destroying
  // the BW framebuffer (no storeBwBuffer). Mutable because the render path is
  // const. See beginStripTarget()/endStripTarget().
#if (FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3) || defined(XP_HOME_BAND_TEST)
  union {
    mutable uint8_t* _stripBuf = nullptr;
    mutable const RecordScope* recorder_;
  };
  bool recordBitmap1Bit(const Bitmap&, int x, int y, int maxWidth, int maxHeight) const;
  bool recordBitmap(const Bitmap&, int x, int y, int maxWidth, int maxHeight, float cropX, float cropY,
                    bool whiteAsTransparent) const;
  bool stageBitmap(const Bitmap&, int x, int y, int maxWidth, int maxHeight, float cropX, float cropY,
                   bool whiteAsTransparent, bool oneBit) const;
  void recordShape(uint8_t kind, int x, int y, int w, int h, Color ink, int width = 0, int radius = 0,
                   uint8_t corners = 15) const;

  // Panel dimensions are uint16_t. Packing the band bounds leaves room for the scoped text owner.
  mutable uint16_t _stripY0 = 0;
  mutable uint16_t _stripRows = 0;
#else
  mutable uint8_t* _stripBuf = nullptr;
  mutable int _stripY0 = 0;
  mutable int _stripRows = 0;
#endif
#if !(FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3)
  mutable bool _stripActive = false;
#endif
  mutable int clipLeft_ = 0;
  mutable int clipTop_ = 0;
  mutable int clipRight_ = 32767;
  mutable int clipBottom_ = 32767;

  // Resolves sized reader-font variants and loads absent variants on demand.
#if defined(XP_APP_TEST) || !defined(XP_SD_FONT_CATALOG)
  FontVariantProvider fontVariantProvider_;
#endif

  // If `text` contains a CJK codepoint that `fontId` cannot render and `fontId`
  // has a registered fallback, returns the fallback id; otherwise returns
  // fontId unchanged. The whole string is routed as a unit so each draw/measure
  // call stays single-font (consistent bit depth, metrics, wrapping).
  struct GlyphContext {
    XpFontGlyphContext glyphs;
    const GfxRenderer* renderer;
    int resolvedFont;
    EpdFontFamily::Style style;
    bool rotated, fallback;
    XpGlyphPaint* paint;
  };
  static_assert(offsetof(GlyphContext, glyphs) == 0);
  // Image polarity follows the strip target only in the opt-in reader path.
  bool skipImageStrip() const {
#if defined(XP_STRIP_RENDER) && XP_STRIP_RENDER
    return false;
#else
    return _stripActive;
#endif
  }
  int imageOrigin() const {
#if defined(XP_STRIP_RENDER) && XP_STRIP_RENDER
    return getWriteOriginY();
#else
    return 0;
#endif
  }
  int imageEnd() const {
#if defined(XP_STRIP_RENDER) && XP_STRIP_RENDER
    return getWriteOriginY() + getWriteRows();
#else
    return panelHeight;
#endif
  }
  uint8_t* imageBuffer() const {
#if defined(XP_STRIP_RENDER) && XP_STRIP_RENDER
    return getWriteTarget();
#else
    return frameBuffer;
#endif
  }

  XpUiPaint uiPaint() const;
  XpGlyphTarget glyphTargetFacts() const;
  XpGlyphTarget glyphTarget() const;
  void glyphSource(const EpdFontData* font, XpGlyphSource& source) const;
  void drawGlyphRun(int fontId, int x, int y, const char* text, bool black, EpdFontFamily::Style style,
                    BidiUtils::BidiBaseDir baseDir, int8_t tracking, bool rotated) const;
#if defined(XP_APP_TEST) || XP_UI_PREPARED_TEXT
  int glyphBaseline(int fontId, int resolvedFontId, bool rotated) const;
  void drawPositionedGlyphRun(int resolvedFontId, bool fallback, int x, int baselineY, const char* text, bool black,
                              EpdFontFamily::Style style, BidiUtils::BidiBaseDir baseDir, int8_t tracking,
                              bool rotated) const;
#endif
  int resolveTextFontId(int fontId, const char* text, EpdFontFamily::Style style) const;

  // Batch-load `text`'s glyphs into an SD-card font's resident mini tables
  // before a per-glyph measure/draw loop runs. Called when resolveTextFontId
  // redirected a string to the SD fallback: UI screens (file browser, home)
  // draw those strings without the reader's FontScan, and every glyph
  // would otherwise fault through the Rust SD miss handler — one .cpfont file
  // open + seek + read per glyph, per redraw, through an 8-slot overflow ring
  // (#2725). One prewarm per string costs a single file open; re-measuring or
  // re-drawing resident glyphs is a RAM-only subset check. No-op for built-in
  // fonts.
  void ensureSdGlyphsResident(int fontId, const char* text, EpdFontFamily::Style style, bool metadataOnly) const;

  void freeBwBufferChunks();
  template <Color color>
  void drawPixelDither(int x, int y) const;
  template <Color color>
  void fillArc(int maxRadius, int cx, int cy, int xDir, int yDir) const;
  // Byte-aligned, orientation-specialized rectangle fill. Rotates the rect's
  // two opposing corners into physical-framebuffer space once, then walks each
  // physical row with head-mask / middle memset / tail-mask byte writes — no
  // per-pixel rotation, no per-pixel RMW.
  template <Color color>
  void fillRectImpl(int x, int y, int width, int height) const;

 public:
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  const PresentationSource* presentationSource() const {
    if (auto* overlay = OwnedPresentation::from(lastSource)) return overlay->root();
    return displayedSource();
  }
  bool isDirectPresentation(const PresentationSource* source, PresentationSource::Replay expected) const {
    return source == &directSource && source->owner == this && source->replay == expected && expected;
  }
  const PresentationSource* displayedSource() const { return lastSource; }
  // A working-canvas clear can precede a failed first reader page.
  const PresentationSource* navigationOrigin() const { return navigationOrigin_; }
  void publishPresentation(const PresentationSource* source) const {
    if (lastSource == source) return;
    auto* next = OwnedPresentation::from(source);
    if (next) next->retain();
    if (navigationOrigin_ && source && source != navigationOrigin_ && !(next && next->isOverlay())) {
      navigationOrigin_->release();
      navigationOrigin_ = nullptr;
    }
    if (auto* old = OwnedPresentation::from(lastSource)) old->release();
    lastSource = source;
  }
  void publishPresentation(void* owner, PresentationSource::Replay replay) const {
    directSource = {owner, replay};
    publishPresentation(&directSource);
  }
  // The sleep transition lends its detached rows only through activity teardown.
  void endSleepUnderlay(const void* owner) const {
    if (directSource.owner == owner) directSource.owner = nullptr;
  }
  void forgetDirectPresentation(const void* owner) const {
    if (directSource.owner == owner) forgetPresentation(&directSource);
  }
  // Keep `next` while the next screen opens. Null, after a refused allocation, keeps no screen.
  void handoffPresentation(OwnedPresentation* next) const {
    auto* current = OwnedPresentation::from(lastSource);
    if (current && current->isOverlay())
      current->replaceUnderlay(next);
    else
      publishPresentation(next);
    if (navigationOrigin_) navigationOrigin_->release();
    navigationOrigin_ = next;  // Transfer the caller's reference through the first complete replacement.
  }
  // The owner releases its kept screen early. The address is only compared, so another owner's screen
  // stays and a second release does nothing. A popup above still holds its own reference.
  bool releaseKept(const OwnedPresentation* screen) const {
    if (!screen || navigationOrigin_ != screen) return false;
    std::exchange(navigationOrigin_, nullptr)->release();
    return true;
  }
  void forgetPresentation(const PresentationSource* source) const {
    if (presentationSource() == source) publishPresentation(nullptr);
  }
#endif
  explicit GfxRenderer(HalDisplay& halDisplay)
      : display(halDisplay), renderMode(BW), orientation(Portrait), fontMap(this) {}
  ~GfxRenderer() { freeBwBufferChunks(); }

  // Setup
  XpNativeProvider textProvider() const;
  // Restart timing and detach a previous full-canvas presentation before clearing.
  void beginCanvasClear() const;
  // Borrow the current framebuffer or strip and font owner without querying scan state.
  void pageTargetFacts(XpPageTarget& out) const;
  void pageTarget(XpPageTarget& out, bool includeScanning = true) const;
  bool drawUiScene(const XpUiScene& scene, const XpUiPaint* resources = nullptr) const;
#if defined(XP_FBF_COMPARE) && XP_FBF_COMPARE
  static constexpr int comparisonBandRows = 17;
  bool compareUiBands(const XpUiScene& scene, const XpUiPaint* resources, PreparedScreenText& text) const;
#endif
  // Shared text/resource services follow this target for the whole synchronous call.
  bool drawUiScene(const XpUiScene& scene, const XpGlyphTarget& target, const XpUiPaint* resources) const;
  void drawUiText(const XpUiCommand& command, XpUiRect clip, const char* text) const;
  void begin();  // must be called right after display.begin()
  void insertFont(int fontId, EpdFontFamily font);
  // Clears both the flash-font map and any SD-font registration for fontId.
  // Coupled to avoid dangling SdCardFont* in sdCardFonts_ when callers free
  // the underlying SdCardFont and forget the SD-side unregister.
  void removeFont(int fontId) {
    ++fontTableGeneration;
    fontMap.erase(fontId);
#ifdef XP_APP_TEST
    sdCardFonts_.erase(fontId);
    sdCardFontScales_.erase(fontId);
#endif
  }
  void setFontCacheManager(FontCacheManager* m) { fontCacheManager_ = m; }
  FontCacheManager* getFontCacheManager() const { return fontCacheManager_; }
  // Batch-prewarm CJK fallback glyphs for a screenful of static strings in ONE
  // SD pass. List screens redraw every visible row on each repaint; without an
  // up-front batch each row's draw prewarms per-string, and under heap
  // pressure (union merge disabled) each string evicts the previous one — SD
  // reads on every repaint forever. Call once when the screen's strings are
  // known (data load); later measures/draws become RAM-only subset hits.
  // No-op when nothing routes to an SD fallback.
  // The getter form fetches strings one at a time (allocation-free — callers
  // must NOT build a concatenated std::string: its bare-new growth aborts on
  // the heap-tight screens this exists for). A null getter result skips that
  // index.
  using TextGetter = const char* (*)(const void* ctx, uint32_t index);
  void prewarmFallbackText(int fontId, TextGetter getter, const void* ctx, uint32_t textCount,
                           EpdFontFamily::Style style = EpdFontFamily::REGULAR) const;
  void prewarmFallbackText(int fontId, const char* text, EpdFontFamily::Style style = EpdFontFamily::REGULAR) const;
  const FontRegistry& getFontMap() const { return fontMap; }
#ifdef XP_APP_TEST
  void registerSdCardFont(int fontId, SdCardFont* font) {
    ++fontTableGeneration;
    sdCardFonts_[fontId] = font;
  }
  void clearSdCardFonts() {
    ++fontTableGeneration;
    sdCardFonts_.clear();
    sdCardFontScales_.clear();
  }
  const std::map<int, SdCardFont*>& getSdCardFonts() const { return sdCardFonts_; }
#endif
  bool isSdCardFont(int fontId) const {
#ifdef XP_APP_TEST
    if (sdCardFonts_.count(fontId)) return true;
#endif
    return xp_font_registry_query(fontMap.raw(), XP_FONT_SD, fontId, 0, nullptr).value != 0;
  }
#ifdef XP_APP_TEST
  // TTF (vector) fonts rendered via TtfEpdFont/FreeInkFont. Registered like an
  // ordinary EpdFontFamily (insertFont), plus tracked here so ensureSdCardFontReady()
  // rebuilds their per-page glyph set on demand — the eager analogue of the SD
  // font prewarm. The TtfEpdFont is owned by the caller (SdCardFontSystem).
  void registerTtfFont(int fontId, TtfEpdFont* font) {
    ++fontTableGeneration;
    ttfFonts_[fontId] = font;
  }
  void unregisterTtfFont(int fontId) {
    ++fontTableGeneration;
    ttfFonts_.erase(fontId);
  }
  const std::map<int, TtfEpdFont*>& getTtfFonts() const { return ttfFonts_; }
#endif
  // Fallback IDs live in the Rust loaded-font registry via FontRegistry::setFallback.
  // A size-matched SD fallback routes the whole UI string when the primary lacks CJK coverage.
  // resolveTextFontId() queries that registry through fontMap.fallback().
  void setFallbackFont(int primaryFontId, int fallbackFontId) {
    ++fontTableGeneration;
    fontMap.setFallback(primaryFontId, fallbackFontId);
  }
  void clearFallbackFonts() {
    ++fontTableGeneration;
    fontMap.clearFallbacks();
  }

#if defined(XP_APP_TEST) || !defined(XP_SD_FONT_CATALOG)
  void setFontVariantProvider(const FontVariantProvider& provider) { fontVariantProvider_ = provider; }
#endif
  int resolveFontVariant(int fontId, float scale) const;
  int resolveNonSdFontVariant(int fontId, float scale) const;
  // Native fallback is restricted to builtin/vector fonts in catalog builds.
  bool ensureNonSdFontLoaded(const int fontId) const {
#if defined(XP_APP_TEST) || !defined(XP_SD_FONT_CATALOG)
    return fontMap.count(fontId) ||
           (fontVariantProvider_.load && fontVariantProvider_.load(fontVariantProvider_.ctx, fontId) &&
            fontMap.count(fontId));
#else
    return fontMap.count(fontId);
#endif
  }
  // True when fontId is registered, loading it through its owner if needed.
  bool ensureFontLoaded(const int fontId) const {
    if (fontMap.count(fontId) != 0) return true;
#ifdef XP_SD_FONT_CATALOG
    const XpRegisteredFont entry{fontId, {}, 0};
    return xp_font_registry_update(const_cast<XpLoadedFonts*>(fontMap.raw()), XP_FONT_ENSURE_LOADED, &entry);
#else
    return ensureNonSdFontLoaded(fontId);
#endif
  }
  // Ensure SD card font glyph data is loaded for the given text. Called from layout code
  // (which holds a const GfxRenderer&) before measuring word widths. Safe to call on non-SD fonts (no-op).
  // styleMask: bitmask of styles to prepare (bit 0=regular, 1=bold, 2=italic, 3=bold-italic).
  void ensureSdCardFontReady(int fontId, const char* utf8Text, uint8_t styleMask = 0x0F) const;
  // Packed variant for the paragraph layout path: each segment holds
  // consecutive NUL-terminated words (WordStore chunks), so a whole paragraph
  // is scanned without materializing per-word strings.
  void ensureSdCardFontReady(int fontId, const char* const* segments, const size_t* segmentLens, size_t segmentCount,
                             bool includeSpace, bool includeHyphen, uint8_t styleMask = 0x0F,
                             bool includeSmallCaps = false) const;

  // Orientation control (affects logical width/height and coordinate transforms)
  void setOrientation(const Orientation o) { orientation = o; }
  Orientation getOrientation() const { return orientation; }

  // Fading fix control
  void setFadingFix(const bool enabled) { fadingFix = enabled; }

  // Screen ops
  int getScreenWidth() const;
  int getScreenHeight() const;
  void tapToLogical(float nx, float ny, int& outX, int& outY) const;
  void displayBuffer(HalDisplay::RefreshMode refreshMode = HalDisplay::FAST_REFRESH) const;
  // One-shot: the next buffer or grayscale base display uses `mode`
  // instead of what its caller asked for, then the override clears itself.
  // Lets a closing overlay (the control center's refresh tile) hand a
  // ghost-cleanup waveform to the repaint of whatever screen is underneath,
  // which it cannot reach directly.
  void promoteNextRefresh(const HalDisplay::RefreshMode mode) const {
    promotedRefreshPending_ = true;
    promotedRefresh_ = mode;
  }
  // Non-blocking refresh: starts the waveform and returns so CPU work (e.g.
  // grayscale strip rendering) can overlap the panel's refresh time. The
  // framebuffer must stay untouched until waitRefreshComplete(). Falls back to
  // a blocking refresh when fadingFix is enabled or the panel lacks deferral
  // support. See HalDisplay::displayBufferAsync for the baseline contract.
  void displayBufferAsync(HalDisplay::RefreshMode refreshMode = HalDisplay::FAST_REFRESH) const;
  void waitRefreshComplete() const;
  // True when displayBufferAsync() genuinely overlaps: panel defers and
  // fadingFix isn't forcing the blocking path. Callers can skip overlap
  // scaffolding (e.g. whole-plane grayscale buffers) when false.
  bool supportsAsyncRefresh() const;
  // True when the display can overlap an ordinary B/W refresh with grayscale
  // composition without bypassing a required grayscale base waveform.
  HalDisplay::GrayscaleCapabilities grayscaleCapabilities(
      HalDisplay::GrayscaleMode mode = HalDisplay::GrayscaleMode::Overlay) const;
  // Compatibility queries for Overlay mode.
  bool supportsAsyncGrayscaleBase() const;
  // Output of screenRectToAlignedMemRect: a rectangle in panel-memory
  // coordinates whose x and width are guaranteed to be multiples of 8 (the
  // SDK's EInkDisplay::displayWindow alignment requirement). `valid == false`
  // means the input was empty or fully outside the panel.
  struct AlignedMemRect {
    uint16_t x = 0;
    uint16_t y = 0;
    uint16_t w = 0;
    uint16_t h = 0;
    bool valid = false;
  };

  AlignedMemRect alignedWindow(int x, int y, int width, int height) const;
  void displayWindow(int x, int y, int width, int height) const;
  void invertScreen() const;
  void clearScreen(uint8_t color = 0xFF) const;
  void getOrientedViewableTRBL(int* outTop, int* outRight, int* outBottom, int* outLeft) const;

  // Tiled grayscale strip target. While active, drawPixel() and clearScreen()
  // operate on `scratch` (panelWidthBytes * stripRows bytes, holding physical
  // rows [stripY0, stripY0 + stripRows)) instead of the framebuffer; pixels
  // whose physical row falls outside the band are clipped. The clip is applied
  // after the orientation rotate, so it is orientation-agnostic. Used to render
  // grayscale planes band-by-band without a full second buffer.
#if defined(XP_STRIP_RENDER) && XP_STRIP_RENDER
  void copyStatusToStrip(int top, bool sourceInverted) const;
#endif
  void beginStripTarget(uint8_t* scratch, int stripY0, int stripRows) const;
  void endStripTarget() const;
#if (FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3) || defined(XP_HOME_BAND_TEST)
  bool recordingPlan() const { return _stripRows == UINT16_MAX; }
  bool recordUiImage(const XpPlanImage& image) const;
  // A recording and a transfer strip are mutually exclusive render targets.
  class RecordScope {
    friend class GfxRenderer;
    const GfxRenderer& renderer;
    XpUiPlan& plan;
    const XpUiRecorder* resources;
    PreparedScreenText* previousText;
    bool scene(const XpUiScene&) const;

   public:
    RecordScope(const GfxRenderer& renderer, XpUiPlan& plan, const XpUiRecorder* resources = nullptr)
        : renderer(renderer), plan(plan), resources(resources), previousText(renderer.preparedText) {
      assert(!renderer._stripActive && !renderer.recordingPlan());
      renderer.preparedText = nullptr;
      renderer.recorder_ = this;
      renderer._stripRows = UINT16_MAX;
    }
    RecordScope(const RecordScope&) = delete;
    ~RecordScope() {
      renderer.preparedText = previousText;
      renderer._stripBuf = nullptr;
      renderer._stripRows = 0;
    }
  };
  XpUiPlan* currentPlan() const { return recordingPlan() ? &recorder_->plan : nullptr; }
  // Inclusive physical pixel bounds of a clipped, logical resource rectangle.
  bool physicalBounds(XpUiRect logical, int& left, int& top, int& right, int& bottom) const;
  // Bind a private raster target during admission without starting a panel operation.
  class PreparedPlane {
    GfxRenderer& owner;
    RenderMode previous;
    bool absolute;

   public:
    PreparedPlane(GfxRenderer& r, uint8_t* buffer, int y, int rows, RenderMode mode, bool gray)
        : owner(r), previous(r.renderMode), absolute(r.absoluteGrayPlanes) {
      assert(!r._stripActive && !r.recordingPlan());
      r.beginStripTarget(buffer, y, rows);
      r.renderMode = mode;
      r.absoluteGrayPlanes = gray;
    }
    ~PreparedPlane() {
      owner.endStripTarget();
      owner.renderMode = previous;
      owner.absoluteGrayPlanes = absolute;
    }
  };
#endif

  // Band culling for tiled grayscale. Takes a glyph bounding box in logical
  // screen coords and returns false only when a strip is active AND the box's
  // physical y-extent lies entirely outside the active band, letting callers
  // skip an expensive bitmap decode. Returns true when no strip is active.
  // Corners are rotated to physical, so it is orientation-aware.
  bool glyphIntersectsStrip(int x0, int y0, int x1, int y1) const;

  // Active pixel-write target for raw writers (DirectPixelWriter) that bypass
  // drawPixel for speed. When a strip target is active these return the band
  // scratch plus its physical-row origin and extent; otherwise the full
  // framebuffer ([0, panelHeight)). Writers subtract the origin and clip to the
  // extent, so they honor tiled-grayscale banding without per-pixel method calls.
  uint8_t* getWriteTarget() const { return _stripActive ? _stripBuf : frameBuffer; }
  int getWriteOriginY() const { return _stripActive ? _stripY0 : 0; }
  int getWriteRows() const { return _stripActive ? _stripRows : panelHeight; }

  // Drawing
  // UI drawing clip in logical coordinates; independent of panel orientation.
  std::array<int, 4> getClipRect() const {
    return {clipLeft_, clipTop_, clipRight_ - clipLeft_, clipBottom_ - clipTop_};
  }
  void setClipRect(int x, int y, int width, int height) const {
    clipLeft_ = x;
    clipTop_ = y;
    clipRight_ = x + width;
    clipBottom_ = y + height;
  }
  void drawPixel(int x, int y, bool state = true) const;
  void drawLine(int x1, int y1, int x2, int y2, bool state = true) const;
  void drawLine(int x1, int y1, int x2, int y2, int lineWidth, bool state) const;
  void drawArc(int maxRadius, int cx, int cy, int xDir, int yDir, int lineWidth, bool state) const;
  void drawRect(int x, int y, int width, int height, bool state = true) const;
  void drawRect(int x, int y, int width, int height, int lineWidth, bool state) const;
  void drawRoundedRect(int x, int y, int width, int height, int lineWidth, int cornerRadius, bool state) const;
  void drawRoundedRect(int x, int y, int width, int height, int lineWidth, int cornerRadius, bool roundTopLeft,
                       bool roundTopRight, bool roundBottomLeft, bool roundBottomRight, bool state) const;
  void maskRoundedRectOutsideCorners(int x, int y, int width, int height, int radius, Color color = Color::White) const;
  void fillRect(int x, int y, int width, int height, bool state = true) const;
  void fillRectDither(int x, int y, int width, int height, Color color) const;
  void fillRoundedRect(int x, int y, int width, int height, int cornerRadius, Color color) const;
  void fillRoundedRect(int x, int y, int width, int height, int cornerRadius, bool roundTopLeft, bool roundTopRight,
                       bool roundBottomLeft, bool roundBottomRight, Color color) const;
  void drawImage(const uint8_t bitmap[], int x, int y, int width, int height) const;
  void drawIcon(const uint8_t bitmap[], int x, int y, int size) const;
  bool drawBitmap(const Bitmap& bitmap, int x, int y, int maxWidth, int maxHeight, float cropX = 0, float cropY = 0,
                  bool whiteAsTransparent = false) const;
  bool drawBitmap1Bit(const Bitmap& bitmap, int x, int y, int maxWidth, int maxHeight) const;
  // Counter-invert content images in the logical framebuffer so output-level
  // dark mode leaves their original polarity unchanged.
  void preserveImagePolarity(int x, int y, int width, int height) const;
  void fillPolygon(const int* xPoints, const int* yPoints, int numPoints, bool state = true) const;

  // Snapshot / restore a screen-coordinate framebuffer region (byte-aligned in
  // panel memory). readFramebufferRegion returns the bytes written to dst, or
  // 0 when the region is empty, offscreen, or exceeds dstCapacity. Pass the
  // same rectangle to writeFramebufferRegion to restore the saved pixels.
  // Enables partial-repaint patterns (e.g. moving a selection highlight)
  // without re-rendering the whole page.
  size_t readFramebufferRegion(int x, int y, int w, int h, uint8_t* dst, size_t dstCapacity) const;
  void writeFramebufferRegion(int x, int y, int w, int h, const uint8_t* src);

  // Text
  // Layout may use advance-only SD font tables; rendered measurement includes kerning and ligatures.
  enum class TextMeasureMode { Layout, Rendered };
  int getTextWidth(int fontId, const char* text, EpdFontFamily::Style style = EpdFontFamily::REGULAR,
                   BidiUtils::BidiBaseDir baseDir = BidiUtils::BidiBaseDir::AUTO) const;
  void drawCenteredText(int fontId, int y, const char* text, bool black = true,
                        EpdFontFamily::Style style = EpdFontFamily::REGULAR,
                        BidiUtils::BidiBaseDir baseDir = BidiUtils::BidiBaseDir::AUTO) const;
  void drawText(int fontId, int x, int y, const char* text, bool black = true,
                EpdFontFamily::Style style = EpdFontFamily::REGULAR,
                BidiUtils::BidiBaseDir baseDir = BidiUtils::BidiBaseDir::AUTO, int8_t tracking = 0) const;
  // Draws one glyph at scale256/256 of its size with its baseline at baselineY (drop caps).
  // Outlines are bilinearly resampled from the font bitmap, so no larger font is loaded.
  // Returns the scaled advance in pixels.
  int drawScaledCodepoint(int fontId, uint32_t cp, EpdFontFamily::Style style, int x, int baselineY,
                          int scale256) const;
  // Unscaled metrics for laying out drawScaledCodepoint: advance (12.4 fixed point) and top bearing.
  bool getCodepointMetrics(int fontId, uint32_t cp, EpdFontFamily::Style style, int32_t& advanceFP, int& top) const;
  int getSpaceWidth(int fontId, EpdFontFamily::Style style = EpdFontFamily::REGULAR) const;
  /// Returns the total inter-word advance: fp4::toPixel(spaceAdvance + kern(leftCp,' ') + kern(' ',rightCp)).
  /// Using a single snap avoids the +/-1 px rounding error that arises when space advance and kern are
  /// snapped separately and then added as integers.
  int getSpaceAdvance(int fontId, uint32_t leftCp, uint32_t rightCp, EpdFontFamily::Style style) const;
  /// Returns kerning plus optional tracking between two adjacent codepoints.
  int getKerning(int fontId, uint32_t leftCp, uint32_t rightCp, EpdFontFamily::Style style, int8_t tracking = 0) const;
  int getTextAdvanceX(int fontId, const char* text, EpdFontFamily::Style style, int8_t tracking = 0,
                      BidiUtils::BidiBaseDir baseDir = BidiUtils::BidiBaseDir::AUTO,
                      TextMeasureMode mode = TextMeasureMode::Layout) const;
  int getFontAscenderSize(int fontId) const;
  int getLineHeight(int fontId) const;
  int getLineHeight(int fontId, float compression) const;
  std::string truncatedText(int fontId, const char* text, int maxWidth,
                            EpdFontFamily::Style style = EpdFontFamily::REGULAR) const;
  /// Word-wrap \p text into at most \p maxLines lines, each no wider than
  /// \p maxWidth pixels. Overflowing words and excess lines are UTF-8-safely
  /// truncated with an ellipsis (U+2026).
  std::vector<std::string> wrappedText(int fontId, const char* text, int maxWidth, int maxLines,
                                       EpdFontFamily::Style style = EpdFontFamily::REGULAR) const;

  // Helper for drawing rotated text (90 degrees clockwise, for side buttons)
  void drawTextRotated90CW(int fontId, int x, int y, const char* text, bool black = true,
                           EpdFontFamily::Style style = EpdFontFamily::REGULAR) const;
  int getTextHeight(int fontId) const;

  // Grayscale functions
  void setRenderMode(RenderMode mode);
  RenderMode getRenderMode() const { return renderMode; }
  // Grayscale preconditioning settle pass (no-op on X4). The rect overload
  // takes the gray region in LOGICAL screen coordinates and rotates it to the
  // panel; the no-arg overload settles the full frame. Call after the BW base
  // frame is displayed and before the grayscale planes are written.
  bool displayRetainedGrayscaleOverlay(int x, int y, int width, int height, bool restore = false) const;
  void preconditionGrayscale() const;
  void preconditionGrayscale(int x, int y, int w, int h) const;
  // Display the framebuffer as the base frame for a grayscale overlay that
  // follows (X3: OEM differential base waveform; others: plain display with
  // `fallback`).
  void displayGrayscaleBase(HalDisplay::RefreshMode fallback = HalDisplay::HALF_REFRESH) const;
  bool displayGrayscaleBase(HalDisplay::GrayscaleMode mode,
                            HalDisplay::RefreshMode fallback = HalDisplay::HALF_REFRESH) const;
  void copyGrayscaleLsbBuffers() const;
  void copyGrayscaleMsbBuffers() const;
  void displayGrayBuffer() const;
  // Active input encoding, used when drawing monochrome overlays into planes.
  bool grayPlanesAreAbsolute() const { return absoluteGrayPlanes; }

  // Tiled grayscale (X4): stream one band of a plane straight to controller RAM
  // from `scratch` (panelWidthBytes * numRows, physical rows [yStart, yStart+
  // numRows)), bypassing the framebuffer. grayscaleCapabilities().stripUploads gates use.
  void writeGrayscalePlaneStrip(bool lsbPlane, const uint8_t* scratch, int yStart, int numRows) const;
  bool storeBwBuffer();  // Returns true if buffer was stored successfully
  // Restore and free the stored buffer. resyncPanelBaseline rewrites the
  // controller's differential baseline to the restored frame — correct after
  // a grayscale render (the glass matches the stored BW plane), WRONG when
  // the glass shows content painted after the store (overlay chrome): the
  // next differential would treat that content as already erased and leave
  // it on the glass. Such callers pass false so the baseline keeps tracking
  // what was last pushed.
  void restoreBwBuffer(bool resyncPanelBaseline = true);
  // Free a stored buffer without restoring it (the page under it changed).
  void discardStoredBwBuffer() { freeBwBufferChunks(); }
  void cleanupGrayscaleWithFrameBuffer() const;

  // Font helpers
#ifdef XP_APP_TEST
  const uint8_t* getGlyphBitmap(const EpdFontData* fontData, const EpdGlyph* glyph) const;
#endif

  // Lend the 48 KB framebuffer's bytes to a memory-hungry phase (chapter
  // builds) WITHOUT freeing the allocation, so it never moves and repeated
  // loans cannot fragment the heap. Between release and restore NOTHING may
  // draw or display — the panel keeps showing its last refreshed image. The
  // lent bytes are published via buildscratch::claim() for consumers like
  // InflateStream. restore returns the buffer white, so the caller must
  // redraw the full screen; it cannot fail (no allocation involved).
  void releaseFrameBufferForBuild();
  bool restoreFrameBufferAfterBuild();
#if FREEINK_BAND_ONLY
  static constexpr bool hasFrameBuffer() { return false; }
#else
  bool hasFrameBuffer() const { return frameBuffer != nullptr; }
#endif
  bool canDrawReaderUi() const {
#if FREEINK_UC8253_RESIDENT_ONLY
    if (display.usesBandPath()) return !buildOwnsDisplay;
#endif
    return hasFrameBuffer();
  }
  // Bumped by every loan. A loan returns the buffer white, so a caller that ran code which may lend
  // (e.g. a background chapter-build step) compares this to know the page it drew is gone.
  uint32_t frameBufferLoanCount() const { return frameBufferLoans; }

  // RAII form of the loan above, for blocking build regions with early-return
  // error paths: restores on scope exit (or explicitly via end()). Display the
  // popup/screen the panel should hold BEFORE constructing one. Constructing
  // while the framebuffer is already lent yields an inert loan (nesting-safe).
  class FrameBufferLoan {
   public:
    explicit FrameBufferLoan(GfxRenderer& renderer);
    ~FrameBufferLoan() { end(); }
    void end();
    FrameBufferLoan(const FrameBufferLoan&) = delete;
    FrameBufferLoan& operator=(const FrameBufferLoan&) = delete;

   private:
    GfxRenderer& renderer_;
    bool active_ = false;
  };

  // Low level functions
  uint8_t* getFrameBuffer() const;
  size_t getBufferSize() const;
  uint16_t getDisplayWidth() const { return panelWidth; }
  uint16_t getDisplayHeight() const { return panelHeight; }
  uint16_t getDisplayWidthBytes() const { return panelWidthBytes; }

  // Region cache: take a logical (orientation-aware) rect, hit the framebuffer
  // bytes that the rect can have touched, and pump them in or out of a caller-
  // supplied buffer. Used by HomeActivity to snapshot just the cover tile
  // (~16 KB in Portrait) instead of cloning the entire 48 KB framebuffer.
  //
  // getRegionByteSize: required buffer length for the rect at current orientation.
  // copyRegionToBuffer / copyBufferToRegion: false if `bufSize` is smaller than that.
  size_t getRegionByteSize(int logicalX, int logicalY, int logicalW, int logicalH) const;
  bool copyRegionToBuffer(int logicalX, int logicalY, int logicalW, int logicalH, uint8_t* buf, size_t bufSize) const;
  bool copyBufferToRegion(int logicalX, int logicalY, int logicalW, int logicalH, const uint8_t* buf,
                          size_t bufSize) const;
};
