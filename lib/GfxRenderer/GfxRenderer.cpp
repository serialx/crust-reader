#include "GfxRenderer.h"

#include "../ImageOps/include/ImageOpsConfig.h"
#if CROSSPOINT_ACCELERATED_IMAGES
#include "ImagePackedWriter.h"
#endif
#if XP_UI_PREPARED_TEXT && (defined(XP_APP_TEST) || XP_FBF_COMPARE)
// Only comparison chrome and pixel fixtures mix SDK labels with native
// drawText calls. The shipped viewer and reader emit prepared labels in Rust.
#include "PreparedScreenText.h"
#endif

#include <BidiUtils.h>
#include <BoardConfig.h>
#include <BuildScratch.h>
#include <BuiltinReaderFonts.h>
#include <HalGPIO.h>
#include <Logging.h>
#include <MemoryManager.h>
#ifdef XP_APP_TEST
#include <SdCardFont.h>
#endif
#ifdef XP_APP_TEST
#include <TtfEpdFont.h>
#endif
#include <Utf8.h>

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <esp_memory_utils.h>
#endif
#include <algorithm>

#include "../Memory/Memory.h"
#include "FontCacheManager.h"

int GfxRenderer::resolveFontVariant(int fontId, float scale) const {
  if (std::fabs(scale - 1.0f) < 0.05f) return fontId;
  if (const int builtin = builtinReaderFontVariant(fontId, scale); builtin != 0) {
    return fontMap.count(builtin) ? builtin : 0;
  }
#ifdef XP_SD_FONT_CATALOG
  if (const int sd = xp_sd_font_variant(fontMap.raw(), fontId, scale); sd != 0) return sd;
#endif
  return resolveNonSdFontVariant(fontId, scale);
}

int GfxRenderer::resolveNonSdFontVariant(int fontId, float scale) const {
  if (const int builtin = builtinReaderFontVariant(fontId, scale); builtin != 0) {
    return fontMap.count(builtin) ? builtin : 0;
  }
#if defined(XP_APP_TEST) || !defined(XP_SD_FONT_CATALOG)
  return fontVariantProvider_.resolveFont(fontId, scale);
#else
  return 0;
#endif
}

XpGlyphTarget GfxRenderer::glyphTarget() const {
  auto target = glyphTargetFacts();
  target.scanning = fontCacheManager_ && fontCacheManager_->isScanning();
  return target;
}

XpGlyphTarget GfxRenderer::glyphTargetFacts() const {
  return {getWriteTarget(),
          static_cast<uint32_t>(panelWidthBytes * getWriteRows()),
          panelWidth,
          panelHeight,
          panelWidthBytes,
          getWriteOriginY(),
          getWriteRows(),
          {clipLeft_, clipTop_, clipRight_, clipBottom_},
          static_cast<uint8_t>(orientation),
          static_cast<uint8_t>(renderMode),
          static_cast<uint8_t>(grayPlanesAreAbsolute()),
          static_cast<uint8_t>(_stripActive),
          0};
}

void GfxRenderer::glyphSource(const EpdFontData* font, XpGlyphSource& source) const {
  xp_font_registry_source(fontMap.raw(), font, &source);
}

void GfxRenderer::ensureSdCardFontReady(int fontId, const char* utf8Text, uint8_t styleMask) const {
  const size_t length = strlen(utf8Text);
  const XpSdfontTexts texts{&utf8Text, &length, 1, nullptr, false, false, false};
  xp_sd_font_prepare(fontMap.raw(), fontId, &texts, styleMask);
#ifdef XP_APP_TEST
  auto it = sdCardFonts_.find(fontId);
  if (it != sdCardFonts_.end()) {
    std::string shaped;
    BidiUtils::appendShapedRtlTokens(utf8Text, shaped);
    int missed = it->second->buildAdvanceTable(utf8Text, styleMask, shaped.empty() ? nullptr : shaped.c_str());
    if (missed > 0) {
      LOG_DBG("GFX", "ensureSdCardFontReady: %d glyph(s) not found", missed);
    }
    return;
  }
  // TTF (vector) fonts need nothing here: getGlyph faults glyphs in on demand
  // (glyphMissHandler), and the page's set is batch-warmed by the render scan's
  // prewarmCache(). Pre-faulting a whole chapter's text during layout would just
  // thrash the page-bounded cache, so it is intentionally omitted.
#endif
}

void GfxRenderer::ensureSdCardFontReady(const int fontId, const char* const* segments, const size_t* segmentLens,
                                        const size_t segmentCount, const bool includeSpace, const bool includeHyphen,
                                        const uint8_t styleMask, const bool includeSmallCaps) const {
  const XpSdfontTexts texts{segments,     segmentLens,   segmentCount,    nullptr,
                            includeSpace, includeHyphen, includeSmallCaps};
  xp_sd_font_prepare(fontMap.raw(), fontId, &texts, styleMask);
#ifdef XP_APP_TEST
  auto it = sdCardFonts_.find(fontId);
  if (it != sdCardFonts_.end()) {
    // Augment the persistent advance-only table for layout measurement.
    // The table survives across paragraphs/sections (capped per font), so
    // repeated indexing of the same SD font amortizes glyph-metric SD reads.
    std::string shaped;
    for (size_t seg = 0; seg < segmentCount; seg++) {
      const char* p = segments[seg];
      const char* const end = p + segmentLens[seg];
      while (p < end) {
        BidiUtils::appendShapedRtlTokens(p, shaped);
        p += strlen(p) + 1;
      }
    }
    int missed =
        it->second->buildAdvanceTablePacked(segments, segmentLens, segmentCount, includeSpace, includeHyphen, styleMask,
                                            shaped.empty() ? nullptr : shaped.c_str(), includeSmallCaps);
    if (missed > 0) {
      LOG_DBG("GFX", "ensureSdCardFontReady: %d glyph(s) not found", missed);
    }
    return;
  }
  // TTF (vector) fonts: nothing to do — glyphs fault in on demand at getGlyph
  // and the page is batch-warmed by the render scan (see the other overload).
#endif
}

void GfxRenderer::begin() {
#if !FREEINK_BAND_ONLY
#if FREEINK_UC8253_RESIDENT_ONLY
  const bool buffered = !display.usesBandPath();
#else
  constexpr bool buffered = true;
#endif
  if (buffered) frameBuffer = display.getFrameBuffer();
  if (buffered && !frameBuffer) {
    LOG_ERR("GFX", "!! No framebuffer");
    assert(false);
  }
#endif
  panelWidth = display.getDisplayWidth();
  panelHeight = display.getDisplayHeight();
  panelWidthBytes = display.getDisplayWidthBytes();
#if !(FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3)
  frameBufferSize = display.getBufferSize();
#endif
#if !FREEINK_BAND_ONLY
  if (buffered) bwBufferChunks.assign((getBufferSize() + BW_BUFFER_CHUNK_SIZE - 1) / BW_BUFFER_CHUNK_SIZE, nullptr);
#endif

  // Evictable-cache sinks for the SDK memory manager: layout's OOM choke
  // points (WordStore/TextBlock) call ensureFree() to flush these and retry
  // before failing a section build. Both caches rebuild transparently from SD
  // or flash on the next glyph access. The SD-font persistent advance table is
  // deliberately NOT a sink: evicting it mid-paragraph would make later
  // measurements in the same layout pass return 0-width advances.
  // Keep this order in sync with Rust reader reclaim in
  // rust/crates/xp-ffi/src/app/epub/section_owner/allocator.rs (reclaim_caches).
  auto& memoryManager = freeink::MemoryManager::instance();
  memoryManager.registerSink({"gfx.renderGlyphCache", 50, [this](size_t) -> size_t {
                                return fontCacheManager_ ? xp_font_cache_release(fontMap.raw(), XP_FONT_EVICT_RENDER)
                                                         : 0;
                              }});
  memoryManager.registerSink({"gfx.sdFontMini", 60, [this](size_t) -> size_t {
                                return xp_font_cache_release(fontMap.raw(), XP_FONT_EVICT_SD);
                              }});
#if CROSSPOINT_VECTOR_FONTS
  memoryManager.registerSink({"gfx.ttfGlyphArenas", 70, [this](size_t) -> size_t {
                                return xp_font_cache_release(fontMap.raw(), XP_FONT_EVICT_VECTOR);
                              }});
#endif
  // Last, as in CrossPoint 2.1.0: shapers read or map their tables again.
  memoryManager.registerSink({"gfx.complexShaping", 80, [this](size_t) -> size_t {
                                return xp_font_cache_release(fontMap.raw(), XP_FONT_EVICT_SHAPING);
                              }});
}

void GfxRenderer::releaseFrameBufferForBuild() {
#if FREEINK_UC8253_RESIDENT_ONLY
  if (display.usesBandPath()) {
    // Suppress mid-build draws and keep the stock redraw boundary without lending memory.
    buildOwnsDisplay = true;
    ++frameBufferLoans;
    return;
  }
#endif
#if !FREEINK_BAND_ONLY
  // Lend the framebuffer's bytes IN PLACE: the allocation is never freed, so
  // it cannot move and repeated loans cannot fragment the heap (the previous
  // free+realloc model measurably decayed the max contiguous block over a
  // session). The bytes are deposited in the build-scratch registry so
  // memory-hungry build phases (e.g. InflateStream's tinfl state + window)
  // can claim them instead of allocating.
  uint32_t size = 0;
  uint8_t* scratch = display.lendFrameBufferStorage(&size);
  frameBuffer = nullptr;
  frameBufferLoans++;
  if (scratch) {
    buildscratch::lend(scratch, size);
  }
#endif
}

bool GfxRenderer::restoreFrameBufferAfterBuild() {
#if FREEINK_UC8253_RESIDENT_ONLY
  if (buildOwnsDisplay) {
    buildOwnsDisplay = false;
    return true;
  }
#endif
#if !FREEINK_BAND_ONLY
  buildscratch::reclaim();
  display.returnFrameBufferStorage();  // cannot fail: the allocation was never freed
  frameBuffer = display.getFrameBuffer();
  return frameBuffer != nullptr;
#else
  return true;
#endif
}

GfxRenderer::FrameBufferLoan::FrameBufferLoan(GfxRenderer& renderer) : renderer_(renderer) {
  // Nesting guard: if the framebuffer is already lent out (an outer loan),
  // stay inert so this end() cannot return storage the outer loan still owns.
  if (!renderer_.canDrawReaderUi()) return;
  renderer_.releaseFrameBufferForBuild();
  active_ = true;
}

void GfxRenderer::FrameBufferLoan::end() {
  if (!active_) return;
  active_ = false;
  if (!renderer_.restoreFrameBufferAfterBuild()) {
    // Only reachable if the framebuffer never existed, which begin() already
    // asserts against; kept as a backstop since running blind helps nobody.
    LOG_ERR("GFX", "Framebuffer restore failed - restarting");
    ESP.restart();
  }
}

void GfxRenderer::insertFont(const int fontId, EpdFontFamily font) {
  ++fontTableGeneration;
  const auto entry = font.registration(fontId);
  if (!xp_font_registry_update(fontMap.raw(), XP_FONT_REGISTER, &entry)) {
    LOG_ERR("GFX", "Font ID %d already registered, ignoring duplicate", fontId);
  }
}

int GfxRenderer::resolveTextFontId(const int fontId, const char* text, const EpdFontFamily::Style style) const {
  if (!text || !*text || fontMap.fallback(fontId) == 0) return fontId;
  const auto provider = textProvider();
  return xp_native_resolve(&provider, fontId, reinterpret_cast<const uint8_t*>(text), text ? strlen(text) : 0, style);
}

void GfxRenderer::prewarmFallbackText(const int fontId, const TextGetter getter, const void* ctx,
                                      const uint32_t textCount, const EpdFontFamily::Style style) const {
  if (getter == nullptr || textCount == 0) {
    return;
  }
  // Resolve the fallback id from the first string that actually redirects; a
  // screen with no non-Latin strings resolves nothing and this is a no-op.
  int fallbackFontId = fontId;
  for (uint32_t i = 0; i < textCount && fallbackFontId == fontId; i++) {
    const char* text = getter(ctx, i);
    if (text == nullptr || *text == '\0') continue;
    fallbackFontId = resolveTextFontId(fontId, text, style);
  }
  if (fallbackFontId == fontId) {
    return;
  }
  if (!isSdCardFont(fallbackFontId)) return;
#ifdef XP_APP_TEST
  const auto sdIt = sdCardFonts_.find(fallbackFontId);
#endif
  const uint8_t styleMask = static_cast<uint8_t>(1u << (static_cast<uint8_t>(style) & 0x03));
  // Append one virtual index for U+2026: truncation measures every long row
  // as "label…", so an ellipsis missing from the batch forces a union rebuild
  // on the first repaint.
  struct WrapCtx {
    TextGetter getter;
    const void* ctx;
    uint32_t count;
  } wrap{getter, ctx, textCount};
  const auto withEllipsis = [](const void* wc, uint32_t i) -> const char* {
    const auto* w = static_cast<const WrapCtx*>(wc);
    return i < w->count ? w->getter(w->ctx, i) : "\xe2\x80\xa6";
  };
  // loadKernLig=false: see ensureSdGlyphsResident below.
#ifdef XP_APP_TEST
  if (sdIt != sdCardFonts_.end()) {
    sdIt->second->prewarm(withEllipsis, &wrap, textCount + 1, styleMask, /*metadataOnly=*/false,
                          /*loadKernLig=*/false);
    return;
  }
#endif
  xp_sd_font_prewarm(fontMap.raw(), fallbackFontId, withEllipsis, &wrap, textCount + 1, styleMask, false, false, true);
}

void GfxRenderer::prewarmFallbackText(const int fontId, const char* text, const EpdFontFamily::Style style) const {
  if (text == nullptr || *text == '\0') {
    return;
  }
  const int resolvedFontId = resolveTextFontId(fontId, text, style);
  if (resolvedFontId != fontId) {
    ensureSdGlyphsResident(resolvedFontId, text, style, false);
  }
}

void GfxRenderer::ensureSdGlyphsResident(const int fontId, const char* text, const EpdFontFamily::Style style,
                                         const bool metadataOnly) const {
  if (!isSdCardFont(fontId)) return;
#ifdef XP_APP_TEST
  const auto sdIt = sdCardFonts_.find(fontId);
#endif
  // SUP/SUB bits don't select a distinct .cpfont style bitstream — mask to the
  // base style. resolveStyleMask() inside prewarm folds absent styles.
  // loadKernLig=false: redirected fallback strings (non-Latin titles,
  // filenames) have no useful kern pairs, and the ~3KB class-table load plus
  // per-rebuild mini-matrix build cost heap and SD time exactly where these
  // strings live (heap-tight UI screens). The reader's PrewarmScope path keeps
  // kern; a kern-wanting request that subset-hits a kern-free mini tops the
  // matrix up in prewarmStyle without re-reading glyphs.
  const uint8_t styleMask = static_cast<uint8_t>(1u << (static_cast<uint8_t>(style) & 0x03));
#ifdef XP_APP_TEST
  if (sdIt != sdCardFonts_.end()) {
    if (xp_font_screen_observe(fontMap.raw(), fontId, style, text)) return;
    sdIt->second->prewarm(text, styleMask, metadataOnly, /*loadKernLig=*/false);
    return;
  }
#endif
  xp_sd_font_prewarm(
      fontMap.raw(), fontId, [](const void* raw, uint32_t) { return static_cast<const char*>(raw); }, text, 1,
      styleMask, metadataOnly, false, true);
}

// Translate logical (x,y) coordinates to physical panel coordinates based on current orientation
// This should always be inlined for better performance
static inline void rotateCoordinates(const GfxRenderer::Orientation orientation, const int x, const int y, int* phyX,
                                     int* phyY, const uint16_t panelWidth, const uint16_t panelHeight) {
  switch (orientation) {
    case GfxRenderer::Portrait: {
      // Logical portrait (480x800) → panel (800x480)
      // Rotation: 90 degrees clockwise
      *phyX = y;
      *phyY = panelHeight - 1 - x;
      break;
    }
    case GfxRenderer::LandscapeClockwise: {
      // Logical landscape (800x480) rotated 180 degrees (swap top/bottom and left/right)
      *phyX = panelWidth - 1 - x;
      *phyY = panelHeight - 1 - y;
      break;
    }
    case GfxRenderer::PortraitInverted: {
      // Logical portrait (480x800) → panel (800x480)
      // Rotation: 90 degrees counter-clockwise
      *phyX = panelWidth - 1 - y;
      *phyY = x;
      break;
    }
    case GfxRenderer::LandscapeCounterClockwise: {
      // Logical landscape (800x480) aligned with panel orientation
      *phyX = x;
      *phyY = y;
      break;
    }
  }
}

using AlignedMemRect = GfxRenderer::AlignedMemRect;

// Translate a screen-coordinate rectangle (the coordinate system used by
// fillRect / drawText / the rest of the renderer's public API) into a
// panel-memory rectangle suitable for direct framebuffer indexing. Rotates
// the rectangle's two opposite corners with rotateCoordinates(), takes the
// bounding box (which naturally swaps width/height in Portrait /
// PortraitInverted), then snaps the x extent outward to multiples of 8 and
// clamps to panel bounds. Precondition: panel dims are multiples of 8 (true
// for the 800x480 panel), so clamping cannot re-break alignment.
static AlignedMemRect screenRectToAlignedMemRect(GfxRenderer::Orientation orientation, int sx, int sy, int sw, int sh,
                                                 uint16_t panelWidth, uint16_t panelHeight) {
  AlignedMemRect out;
  if (sw <= 0 || sh <= 0) return out;

  int x0, y0, x1, y1;
  rotateCoordinates(orientation, sx, sy, &x0, &y0, panelWidth, panelHeight);
  rotateCoordinates(orientation, sx + sw - 1, sy + sh - 1, &x1, &y1, panelWidth, panelHeight);

  const int memXLo = std::min(x0, x1);
  const int memYLo = std::min(y0, y1);
  const int memXHi = std::max(x0, x1) + 1;  // exclusive upper bound
  const int memYHi = std::max(y0, y1) + 1;

  // Snap x outward to multiples of 8.
  int alignedXLo = memXLo & ~0x7;        // round down
  int alignedXHi = (memXHi + 7) & ~0x7;  // round up

  if (alignedXLo < 0) alignedXLo = 0;
  if (alignedXHi > panelWidth) alignedXHi = panelWidth;
  int clampedYLo = memYLo;
  int clampedYHi = memYHi;
  if (clampedYLo < 0) clampedYLo = 0;
  if (clampedYHi > panelHeight) clampedYHi = panelHeight;

  if (alignedXHi <= alignedXLo || clampedYHi <= clampedYLo) return out;

  out.x = static_cast<uint16_t>(alignedXLo);
  out.y = static_cast<uint16_t>(clampedYLo);
  out.w = static_cast<uint16_t>(alignedXHi - alignedXLo);
  out.h = static_cast<uint16_t>(clampedYHi - clampedYLo);
  out.valid = true;
  return out;
}

#if (FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3) || defined(XP_HOME_BAND_TEST)
bool GfxRenderer::recordUiImage(const XpPlanImage& image) const {
  if (!recordingPlan()) return false;
  xp_ui_plan_image(&recorder_->plan, &image, {clipLeft_, clipTop_, clipRight_, clipBottom_}, orientation,
                   esp_ptr_in_drom(image.bits));
  return true;
}
void GfxRenderer::recordShape(uint8_t kind, int x, int y, int w, int h, Color ink, int width, int radius,
                              uint8_t corners) const {
  if (ink == Color::Clear || (kind == XP_UI_STROKE && width <= 0)) return;
  radius = std::max(0, radius);
  XpUiCommand c{};
  if (std::in_range<int16_t>(x) && std::in_range<int16_t>(y) && std::in_range<int16_t>(w) &&
      std::in_range<int16_t>(h) && std::in_range<uint8_t>(width) && std::in_range<uint8_t>(radius)) {
    c.kind = kind;
    c.rect = {static_cast<int16_t>(x), static_cast<int16_t>(y), static_cast<int16_t>(w), static_cast<int16_t>(h)};
    c.width = width;
    c.radius = radius;
    // A zero mask in the scene ABI means all corners. Native callers can disable all four.
    c.corners = corners ? corners : 16;
    c.paint = ink == Color::Black ? 0 : ink == Color::White ? 1 : ink == Color::LightGray ? 2 : 3;
  } else {
    c.kind = UINT8_MAX;
  }
  xp_ui_plan_shape(&recorder_->plan, &c, {clipLeft_, clipTop_, clipRight_, clipBottom_}, orientation);
}
#endif
// IMPORTANT: This function is in critical rendering path and is called for every pixel. Please keep it as simple and
// efficient as possible.
void GfxRenderer::drawPixel(const int x, const int y, const bool state) const {
  if (x < clipLeft_ || y < clipTop_ || x >= clipRight_ || y >= clipBottom_) return;
  int phyX = 0;
  int phyY = 0;

  // Note: this call should be inlined for better performance
  rotateCoordinates(orientation, x, y, &phyX, &phyY, panelWidth, panelHeight);

  // Bounds checking against runtime panel dimensions
  if (phyX < 0 || phyX >= panelWidth || phyY < 0 || phyY >= panelHeight) {
    LOG_ERR("GFX", "!! Outside range (%d, %d) -> (%d, %d)", x, y, phyX, phyY);
    return;
  }

  // Tiled grayscale: redirect writes to the strip scratch and clip to the
  // current band. Single predictable branch on the hot per-pixel path.
  uint8_t* target = frameBuffer;
  uint32_t rowY = static_cast<uint32_t>(phyY);
#if (FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3) || defined(XP_HOME_BAND_TEST)
  if (_stripRows != 0) {
    if (recordingPlan()) {
      recordShape(XP_UI_FILL, x, y, 1, 1, state ? Black : White);
      return;
    }
#else
  if (_stripActive) {
#endif
    if (phyY < _stripY0 || phyY >= _stripY0 + _stripRows) {
      return;  // pixel outside the band currently being rendered
    }
    target = _stripBuf;
    rowY = static_cast<uint32_t>(phyY - _stripY0);
  }

#if FREEINK_BAND_ONLY
  if (!target) return;
#endif
  // Calculate byte position and bit position
  const uint32_t byteIndex = rowY * panelWidthBytes + (phyX / 8);
  const uint8_t bitPosition = 7 - (phyX % 8);  // MSB first

  if (state) {
    target[byteIndex] &= ~(1 << bitPosition);  // Clear bit
  } else {
    target[byteIndex] |= 1 << bitPosition;  // Set bit
  }
}

int GfxRenderer::getTextWidth(const int fontId, const char* text, const EpdFontFamily::Style style,
                              const BidiUtils::BidiBaseDir baseDir) const {
  const auto provider = textProvider();
  return xp_native_width(&provider, fontId, reinterpret_cast<const uint8_t*>(text), text ? strlen(text) : 0, style,
                         static_cast<int32_t>(baseDir));
}

void GfxRenderer::drawCenteredText(const int fontId, const int y, const char* text, const bool black,
                                   const EpdFontFamily::Style style, const BidiUtils::BidiBaseDir baseDir) const {
#if XP_UI_PREPARED_TEXT && (defined(XP_APP_TEST) || XP_FBF_COMPARE)
  if (baseDir == BidiUtils::BidiBaseDir::AUTO && PreparedScreenText::replayNext(*this)) return;
#endif
  const int x = (getScreenWidth() - getTextWidth(fontId, text, style, baseDir)) / 2;
  drawText(fontId, x, y, text, black, style, baseDir);
}

void GfxRenderer::drawText(const int fontId, const int x, const int y, const char* text, const bool black,
                           const EpdFontFamily::Style style, const BidiUtils::BidiBaseDir baseDir,
                           const int8_t tracking) const {
#if XP_UI_PREPARED_TEXT && (defined(XP_APP_TEST) || XP_FBF_COMPARE)
  if (preparedText && baseDir == BidiUtils::BidiBaseDir::AUTO && !tracking) {
    preparedText->plain(fontId, x, y, text, black, style, false);
    return;
  }
#endif
  drawGlyphRun(fontId, x, y, text, black, style, baseDir, tracking, false);
}

void GfxRenderer::drawGlyphRun(const int fontId, const int x, const int y, const char* text, const bool black,
                               const EpdFontFamily::Style style, const BidiUtils::BidiBaseDir baseDir,
                               const int8_t tracking, const bool rotated) const {
  if (!text || !*text) return;
#if defined(XP_APP_TEST) || XP_UI_PREPARED_TEXT
  const int resolved = resolveTextFontId(fontId, text, style);
  drawPositionedGlyphRun(resolved, resolved != fontId, x, y + glyphBaseline(fontId, resolved, rotated), text, black,
                         style, baseDir, tracking, rotated);
}

int GfxRenderer::glyphBaseline(int fontId, int resolvedFontId, bool rotated) const {
  if (rotated) return 0;
  const auto* font = fontMap.data(resolvedFontId);
  int baseline = font ? font->ascender : 0;
  if (resolvedFontId != fontId) baseline += (getLineHeight(fontId) - getLineHeight(resolvedFontId)) / 2;
  return baseline;
}

void GfxRenderer::drawPositionedGlyphRun(int resolvedFontId, bool fallback, int x, int baselineY, const char* text,
                                         bool black, EpdFontFamily::Style style, BidiUtils::BidiBaseDir baseDir,
                                         int8_t tracking, bool rotated) const {
  const auto provider = textProvider();
  XpGlyphPaint paint{glyphTarget(), {}, x, baselineY, static_cast<uint8_t>(black)};
  GlyphContext context{{fontMap.raw(), nullptr}, this, resolvedFontId, style, rotated, fallback, &paint};
#else
  // Keep the buffered glyph setup in its original frame on release builds.
  const auto provider = textProvider();
  const int resolvedFontId = resolveTextFontId(fontId, text, style);
  int baseline = 0;
  if (!rotated) {
    const auto* font = fontMap.data(resolvedFontId);
    if (font) baseline = font->ascender;
  }
  if (!rotated && resolvedFontId != fontId) baseline += (getLineHeight(fontId) - getLineHeight(resolvedFontId)) / 2;
  XpGlyphPaint paint{glyphTarget(), {}, x, y + baseline, static_cast<uint8_t>(black)};
  GlyphContext context{{fontMap.raw(), nullptr}, this,  resolvedFontId, style, rotated,
                       resolvedFontId != fontId, &paint};
#endif
  const auto prepare = [](void* raw, const uint8_t* visual, size_t) -> const void* const* {
    auto& c = *static_cast<GlyphContext*>(raw);
    const auto* text = reinterpret_cast<const char*>(visual);
    const int resolved = c.resolvedFont;
    if (!c.rotated && c.renderer->fontCacheManager_ && c.renderer->fontCacheManager_->isScanning()) {
      c.renderer->fontCacheManager_->recordText(text, resolved, c.style);
      return nullptr;
    }
    if (c.fallback) c.renderer->ensureSdGlyphsResident(resolved, text, c.style, false);
    const auto* font = c.renderer->fontMap.font(resolved, c.style);
    if (!font) {
      LOG_ERR("GFX", "Font %d not found", resolved);
      return nullptr;
    }
    c.glyphs.slot = reinterpret_cast<const void* const*>(&font->data);
    c.renderer->glyphSource(font->data, c.paint->source);
    return reinterpret_cast<const void* const*>(&font->data);
  };
#if (FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3) || defined(XP_HOME_BAND_TEST)
  if (recordingPlan()) {
    xp_ui_plan_text(&recorder_->plan, &provider, resolvedFontId, reinterpret_cast<const uint8_t*>(text), strlen(text),
                    style, tracking, static_cast<int32_t>(baseDir), rotated, &context, prepare, &paint,
                    &xp_font_glyph_miss, [](const uint8_t* p) { return esp_ptr_in_drom(p); });
    return;
  }
#endif
  xp_native_draw_pixels(&provider, resolvedFontId, reinterpret_cast<const uint8_t*>(text), strlen(text), style,
                        tracking, static_cast<int32_t>(baseDir), rotated, &context, prepare, &paint,
                        &xp_font_glyph_miss);
}

void GfxRenderer::drawLine(int x1, int y1, int x2, int y2, const bool state) const {
#if (FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3) || defined(XP_HOME_BAND_TEST)
  if (recordingPlan()) {
    recordShape(XP_UI_LINE, x1, y1, x2 - x1, y2 - y1, state ? Black : White, 1);
    return;
  }
#endif
  if (fontCacheManager_ && fontCacheManager_->isScanning()) return;
  if (x1 == x2) {
    if (x1 < 0 || x1 >= getScreenWidth()) return;
    const int top = std::max(0, std::min(y1, y2));
    const int bottom = std::min(getScreenHeight() - 1, std::max(y1, y2));
    if (top <= bottom) fillRect(x1, top, 1, bottom - top + 1, state);
  } else if (y1 == y2) {
    if (y1 < 0 || y1 >= getScreenHeight()) return;
    const int left = std::max(0, std::min(x1, x2));
    const int right = std::min(getScreenWidth() - 1, std::max(x1, x2));
    if (left <= right) fillRect(left, y1, right - left + 1, 1, state);
  } else {
    // Bresenham's line algorithm — integer arithmetic only
    int dx = x2 - x1;
    int dy = y2 - y1;
    int sx = (dx > 0) ? 1 : -1;
    int sy = (dy > 0) ? 1 : -1;
    dx = sx * dx;  // abs
    dy = sy * dy;  // abs

    int err = dx - dy;
    while (true) {
      drawPixel(x1, y1, state);
      if (x1 == x2 && y1 == y2) break;
      int e2 = 2 * err;
      if (e2 > -dy) {
        err -= dy;
        x1 += sx;
      }
      if (e2 < dx) {
        err += dx;
        y1 += sy;
      }
    }
  }
}

void GfxRenderer::drawLine(int x1, int y1, int x2, int y2, const int lineWidth, const bool state) const {
#if (FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3) || defined(XP_HOME_BAND_TEST)
  if (recordingPlan()) {
    if (lineWidth > 0) recordShape(XP_UI_LINE, x1, y1, x2 - x1, y2 - y1, state ? Black : White, lineWidth);
    return;
  }
#endif
  for (int i = 0; i < lineWidth; i++) {
    drawLine(x1, y1 + i, x2, y2 + i, state);
  }
}

void GfxRenderer::drawRect(const int x, const int y, const int width, const int height, const bool state) const {
#if (FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3) || defined(XP_HOME_BAND_TEST)
  if (recordingPlan()) {
    recordShape(XP_UI_STROKE, x, y, width, height, state ? Black : White, 1);
    return;
  }
#endif
  drawLine(x, y, x + width - 1, y, state);
  drawLine(x + width - 1, y, x + width - 1, y + height - 1, state);
  drawLine(x + width - 1, y + height - 1, x, y + height - 1, state);
  drawLine(x, y, x, y + height - 1, state);
}

// Border is inside the rectangle
void GfxRenderer::drawRect(const int x, const int y, const int width, const int height, const int lineWidth,
                           const bool state) const {
#if (FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3) || defined(XP_HOME_BAND_TEST)
  if (recordingPlan()) {
    if (lineWidth > 0) recordShape(XP_UI_STROKE, x, y, width, height, state ? Black : White, lineWidth);
    return;
  }
#endif
  // Keep the border inside [x, x+width) like the thin overload: the previous
  // right/bottom edges at x+width / y+height sat one pixel outside the rect,
  // so stroked boxes looked shifted against fills computed from the rect.
  for (int i = 0; i < lineWidth; i++) {
    drawLine(x + i, y + i, x + width - 1 - i, y + i, state);
    drawLine(x + width - 1 - i, y + i, x + width - 1 - i, y + height - 1 - i, state);
    drawLine(x + width - 1 - i, y + height - 1 - i, x + i, y + height - 1 - i, state);
    drawLine(x + i, y + height - 1 - i, x + i, y + i, state);
  }
}

void GfxRenderer::drawArc(const int maxRadius, const int cx, const int cy, const int xDir, const int yDir,
                          const int lineWidth, const bool state) const {
  const int stroke = std::min(lineWidth, maxRadius);
  const int innerRadius = std::max(maxRadius - stroke, 0);
  const int outerRadius = maxRadius;

  if (outerRadius <= 0) {
    return;
  }

  const int outerRadiusSq = outerRadius * outerRadius;
  const int innerRadiusSq = innerRadius * innerRadius;

  int xOuter = outerRadius;
  int xInner = innerRadius;

  for (int dy = 0; dy <= outerRadius; ++dy) {
    while (xOuter > 0 && (xOuter * xOuter + dy * dy) > outerRadiusSq) {
      --xOuter;
    }
    // Keep the smallest x that still lies outside/at the inner radius,
    // i.e. (x^2 + y^2) >= innerRadiusSq.
    while (xInner > 0 && ((xInner - 1) * (xInner - 1) + dy * dy) >= innerRadiusSq) {
      --xInner;
    }

    if (xOuter < xInner) {
      continue;
    }

    const int x0 = cx + xDir * xInner;
    const int x1 = cx + xDir * xOuter;
    const int left = std::min(x0, x1);
    const int width = std::abs(x1 - x0) + 1;
    const int py = cy + yDir * dy;

    fillRect(left, py, width, 1, state);
  }
};

// Border is inside the rectangle, rounded corners
void GfxRenderer::drawRoundedRect(const int x, const int y, const int width, const int height, const int lineWidth,
                                  const int cornerRadius, bool state) const {
  drawRoundedRect(x, y, width, height, lineWidth, cornerRadius, true, true, true, true, state);
}

// Border is inside the rectangle, rounded corners
void GfxRenderer::drawRoundedRect(const int x, const int y, const int width, const int height, const int lineWidth,
                                  const int cornerRadius, bool roundTopLeft, bool roundTopRight, bool roundBottomLeft,
                                  bool roundBottomRight, bool state) const {
#if (FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3) || defined(XP_HOME_BAND_TEST)
  if (recordingPlan()) {
    recordShape(XP_UI_STROKE, x, y, width, height, state ? Black : White, lineWidth, cornerRadius,
                roundTopLeft | (roundTopRight << 1) | (roundBottomLeft << 2) | (roundBottomRight << 3));
    return;
  }
#endif
  if (lineWidth <= 0 || width <= 0 || height <= 0) {
    return;
  }

  const int maxRadius = std::min({cornerRadius, width / 2, height / 2});
  if (maxRadius <= 0) {
    drawRect(x, y, width, height, lineWidth, state);
    return;
  }

  const int stroke = std::min(lineWidth, maxRadius);
  const int right = x + width - 1;
  const int bottom = y + height - 1;

  const int horizontalWidth = width - 2 * maxRadius;
  if (horizontalWidth > 0) {
    if (roundTopLeft || roundTopRight) {
      fillRect(x + maxRadius, y, horizontalWidth, stroke, state);
    }
    if (roundBottomLeft || roundBottomRight) {
      fillRect(x + maxRadius, bottom - stroke + 1, horizontalWidth, stroke, state);
    }
  }

  const int verticalHeight = height - 2 * maxRadius;
  if (verticalHeight > 0) {
    if (roundTopLeft || roundBottomLeft) {
      fillRect(x, y + maxRadius, stroke, verticalHeight, state);
    }
    if (roundTopRight || roundBottomRight) {
      fillRect(right - stroke + 1, y + maxRadius, stroke, verticalHeight, state);
    }
  }

  if (roundTopLeft) {
    drawArc(maxRadius, x + maxRadius, y + maxRadius, -1, -1, lineWidth, state);
  }
  if (roundTopRight) {
    drawArc(maxRadius, right - maxRadius, y + maxRadius, 1, -1, lineWidth, state);
  }
  if (roundBottomRight) {
    drawArc(maxRadius, right - maxRadius, bottom - maxRadius, 1, 1, lineWidth, state);
  }
  if (roundBottomLeft) {
    drawArc(maxRadius, x + maxRadius, bottom - maxRadius, -1, 1, lineWidth, state);
  }
}

void GfxRenderer::fillRect(const int x, const int y, const int width, const int height, const bool state) const {
#if (FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3) || defined(XP_HOME_BAND_TEST)
  if (recordingPlan()) {
    recordShape(XP_UI_FILL, x, y, width, height, state ? Black : White);
    return;
  }
#endif
  if (state) {
    fillRectImpl<Color::Black>(x, y, width, height);
  } else {
    fillRectImpl<Color::White>(x, y, width, height);
  }
}

// NOTE: Those are in critical path, and need to be templated to avoid runtime checks for every pixel.
// Any branching must be done outside the loops to avoid performance degradation.
template <>
void GfxRenderer::drawPixelDither<Color::LightGray>(const int x, const int y) const {
  drawPixel(x, y, x % 2 == 0 && y % 2 == 0);
}

template <>
void GfxRenderer::drawPixelDither<Color::DarkGray>(const int x, const int y) const {
  drawPixel(x, y, (x + y) % 2 == 0);  // TODO: maybe find a better pattern?
}

void GfxRenderer::fillRectDither(const int x, const int y, const int width, const int height, Color color) const {
#if (FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3) || defined(XP_HOME_BAND_TEST)
  if (recordingPlan()) {
    recordShape(XP_UI_FILL, x, y, width, height, color);
    return;
  }
#endif
  switch (color) {
    case Color::Clear:
      break;
    case Color::Black:
      fillRectImpl<Color::Black>(x, y, width, height);
      break;
    case Color::White:
      fillRectImpl<Color::White>(x, y, width, height);
      break;
    case Color::LightGray:
      fillRectImpl<Color::LightGray>(x, y, width, height);
      break;
    case Color::DarkGray:
      fillRectImpl<Color::DarkGray>(x, y, width, height);
      break;
  }
}

template <Color C>
void GfxRenderer::fillRectImpl(const int x, const int y, const int width, const int height) const {
  if constexpr (C == Color::Clear) return;
  if (width <= 0 || height <= 0) return;
  if (fontCacheManager_ && fontCacheManager_->isScanning()) return;

  // Clip in logical space.
  const int screenW = getScreenWidth();
  const int screenH = getScreenHeight();
  // Nested pairs inline; the initializer-list forms are calls at -Os.
  const int lx0 = std::max(std::max(0, x), clipLeft_);
  const int ly0 = std::max(std::max(0, y), clipTop_);
  const int lx1 = std::min(std::min(screenW, x + width), clipRight_);
  const int ly1 = std::min(std::min(screenH, y + height), clipBottom_);
  if (lx0 >= lx1 || ly0 >= ly1) return;

  // Rotate the two opposing logical corners into physical-framebuffer space.
  // The bounding rect in physical space is the rect we need to fill — rotation
  // is rigid (no shear/stretch) so the bbox of the two corners IS the rect.
  int paX, paY, pbX, pbY;
  rotateCoordinates(orientation, lx0, ly0, &paX, &paY, panelWidth, panelHeight);
  rotateCoordinates(orientation, lx1 - 1, ly1 - 1, &pbX, &pbY, panelWidth, panelHeight);

  const int phyX0 = std::min(paX, pbX);
  const int phyX1 = std::max(paX, pbX);  // inclusive
  int phyY0 = std::min(paY, pbY);
  int phyY1 = std::max(paY, pbY);

  // Strip mode: clip Y range to the active band and redirect writes.
#if FREEINK_BAND_ONLY
  if (!_stripActive) return;
#endif
  uint8_t* target = getWriteTarget();
  const int originY = getWriteOriginY();
  const int writeRows = getWriteRows();
  phyY0 = std::max(phyY0, originY);
  phyY1 = std::min(phyY1, originY + writeRows - 1);
  if (phyY0 > phyY1) return;

  // Bit/byte layout: MSB-first within a byte, so phyX → bit (7 - (phyX & 7)).
  // Head and tail masks cover only the in-rect bits of the first/last byte.
  const int byteStart = phyX0 >> 3;
  const int byteEnd = phyX1 >> 3;  // inclusive
  const uint8_t headMask = static_cast<uint8_t>(0xFFu >> (phyX0 & 7));
  const uint8_t tailMask = static_cast<uint8_t>(0xFFu << (7 - (phyX1 & 7)));
  const int32_t panelStride = static_cast<int32_t>(panelWidthBytes);

  if constexpr (C == Color::Black || C == Color::White) {
    // Solid fill. Framebuffer: 0 = black, 1 = white.
    const uint8_t fillByte = (C == Color::Black) ? 0x00u : 0xFFu;
    for (int py = phyY0; py <= phyY1; ++py) {
      uint8_t* row = target + static_cast<int32_t>(py - originY) * panelStride;
      if (byteStart == byteEnd) {
        const uint8_t mask = headMask & tailMask;
        if constexpr (C == Color::Black) {
          row[byteStart] &= static_cast<uint8_t>(~mask);
        } else {
          row[byteStart] |= mask;
        }
      } else {
        if constexpr (C == Color::Black) {
          row[byteStart] &= static_cast<uint8_t>(~headMask);
          if (byteEnd > byteStart + 1) {
            memset(row + byteStart + 1, fillByte, byteEnd - byteStart - 1);
          }
          row[byteEnd] &= static_cast<uint8_t>(~tailMask);
        } else {
          row[byteStart] |= headMask;
          if (byteEnd > byteStart + 1) {
            memset(row + byteStart + 1, fillByte, byteEnd - byteStart - 1);
          }
          row[byteEnd] |= tailMask;
        }
      }
    }
  } else {
    // Dither (LightGray / DarkGray). Both patterns have period 2 in logical
    // (x, y), so per physical row we precompute one byte that represents the
    // pattern across an 8-pixel stretch — every full byte in the row uses
    // that same value.
    //
    // dlxPerPhyX / dlyPerPhyX: how logical (x, y) change as phyX increments
    // along a physical row. Derived from inverting rotateCoordinates.
    int dlxPerPhyX = 0, dlyPerPhyX = 0;
    switch (orientation) {
      case Portrait:
        dlxPerPhyX = 0;
        dlyPerPhyX = 1;
        break;
      case PortraitInverted:
        dlxPerPhyX = 0;
        dlyPerPhyX = -1;
        break;
      case LandscapeClockwise:
        dlxPerPhyX = -1;
        dlyPerPhyX = 0;
        break;
      case LandscapeCounterClockwise:
        dlxPerPhyX = 1;
        dlyPerPhyX = 0;
        break;
    }

    // The dither pattern has period 2 in logical space, and each orientation
    // maps py to logical coords with a fixed parity relationship. The
    // blackMask byte therefore repeats with period 2 in py. Precompute both
    // variants outside the row loop to eliminate the per-row switch + 8-bit
    // construction loop.
    uint8_t blackMasks[2];
    for (int parityIdx = 0; parityIdx < 2; ++parityIdx) {
      const int samplePy = phyY0 + parityIdx;
      int lxBase = 0, lyBase = 0;
      switch (orientation) {
        case Portrait:
          lxBase = panelHeight - 1 - samplePy;
          lyBase = byteStart * 8;
          break;
        case PortraitInverted:
          lxBase = samplePy;
          lyBase = panelWidth - 1 - byteStart * 8;
          break;
        case LandscapeClockwise:
          lxBase = panelWidth - 1 - byteStart * 8;
          lyBase = panelHeight - 1 - samplePy;
          break;
        case LandscapeCounterClockwise:
          lxBase = byteStart * 8;
          lyBase = samplePy;
          break;
      }
      uint8_t mask = 0;
      for (int b = 0; b < 8; ++b) {
        const int lx = lxBase + b * dlxPerPhyX;
        const int ly = lyBase + b * dlyPerPhyX;
        bool isBlack;
        if constexpr (C == Color::LightGray) {
          isBlack = ((lx & 1) == 0) && ((ly & 1) == 0);
        } else {  // DarkGray
          isBlack = (((lx + ly) & 1) == 0);
        }
        if (isBlack) mask |= static_cast<uint8_t>(1u << (7 - b));
      }
      blackMasks[samplePy & 1] = mask;
    }

    for (int py = phyY0; py <= phyY1; ++py) {
      const uint8_t blackMask = blackMasks[py & 1];
      const uint8_t whiteMask = static_cast<uint8_t>(~blackMask);

      // Dither writes BOTH inks (the slow path called drawPixel for every
      // pixel — setting or clearing — so we must do the same). Inside the
      // rect mask: write whiteMask (1s where white, 0s where black). Outside
      // the rect mask: leave the framebuffer untouched.
      uint8_t* row = target + static_cast<int32_t>(py - originY) * panelStride;
      if (byteStart == byteEnd) {
        const uint8_t rectMask = headMask & tailMask;
        row[byteStart] = static_cast<uint8_t>((row[byteStart] & ~rectMask) | (rectMask & whiteMask));
      } else {
        row[byteStart] = static_cast<uint8_t>((row[byteStart] & ~headMask) | (headMask & whiteMask));
        if (byteEnd > byteStart + 1) {
          // Period 2, so every full byte in this row is exactly whiteMask.
          memset(row + byteStart + 1, whiteMask, byteEnd - byteStart - 1);
        }
        row[byteEnd] = static_cast<uint8_t>((row[byteEnd] & ~tailMask) | (tailMask & whiteMask));
      }
    }
  }
}

template void GfxRenderer::fillRectImpl<Color::Black>(int, int, int, int) const;
template void GfxRenderer::fillRectImpl<Color::White>(int, int, int, int) const;
template void GfxRenderer::fillRectImpl<Color::LightGray>(int, int, int, int) const;
template void GfxRenderer::fillRectImpl<Color::DarkGray>(int, int, int, int) const;

void GfxRenderer::maskRoundedRectOutsideCorners(const int x, const int y, const int width, const int height,
                                                const int radius, const Color color) const {
  if (radius <= 0 || color == Color::Clear) {
    return;
  }

  const int rr = radius - 1;
  const int rr2 = rr * rr;
  for (int dy = 0; dy < radius; dy++) {
    for (int dx = 0; dx < radius; dx++) {
      const int tx = rr - dx;
      const int ty = rr - dy;
      if (tx * tx + ty * ty > rr2) {
        if (color == Color::White || color == Color::Black) {
          bool state = color == Color::Black;
          drawPixel(x + dx, y + dy, state);                           // top-left
          drawPixel(x + width - 1 - dx, y + dy, state);               // top-right
          drawPixel(x + dx, y + height - 1 - dy, state);              // bottom-left
          drawPixel(x + width - 1 - dx, y + height - 1 - dy, state);  // bottom-right
        } else if (color == Color::LightGray) {
          drawPixelDither<Color::LightGray>(x + dx, y + dy);                           // top-left
          drawPixelDither<Color::LightGray>(x + width - 1 - dx, y + dy);               // top-right
          drawPixelDither<Color::LightGray>(x + dx, y + height - 1 - dy);              // bottom-left
          drawPixelDither<Color::LightGray>(x + width - 1 - dx, y + height - 1 - dy);  // bottom-right
        } else if (color == Color::DarkGray) {
          drawPixelDither<Color::DarkGray>(x + dx, y + dy);                           // top-left
          drawPixelDither<Color::DarkGray>(x + width - 1 - dx, y + dy);               // top-right
          drawPixelDither<Color::DarkGray>(x + dx, y + height - 1 - dy);              // bottom-left
          drawPixelDither<Color::DarkGray>(x + width - 1 - dx, y + height - 1 - dy);  // bottom-right
        }
      }
    }
  }
}

template <Color color>
void GfxRenderer::fillArc(const int maxRadius, const int cx, const int cy, const int xDir, const int yDir) const {
  if (maxRadius <= 0) return;

  if constexpr (color == Color::Clear) {
    return;
  }

  const int radiusSq = maxRadius * maxRadius;

  // Avoid sqrt by scanning from outer radius inward while y grows.
  int x = maxRadius;
  for (int dy = 0; dy <= maxRadius; ++dy) {
    while (x > 0 && (x * x + dy * dy) > radiusSq) {
      --x;
    }
    if (x < 0) break;

    const int py = cy + yDir * dy;
    if (py < 0 || py >= getScreenHeight()) continue;

    int x0 = cx;
    int x1 = cx + xDir * x;
    if (x0 > x1) std::swap(x0, x1);
    const int width = x1 - x0 + 1;

    if (width <= 0) continue;

    if constexpr (color == Color::Black) {
      fillRect(x0, py, width, 1, true);
    } else if constexpr (color == Color::White) {
      fillRect(x0, py, width, 1, false);
    } else {
      // LightGray / DarkGray: use existing dithered fill path.
      fillRectDither(x0, py, width, 1, color);
    }
  }
}

void GfxRenderer::fillRoundedRect(const int x, const int y, const int width, const int height, const int cornerRadius,
                                  const Color color) const {
  fillRoundedRect(x, y, width, height, cornerRadius, true, true, true, true, color);
}

void GfxRenderer::fillRoundedRect(const int x, const int y, const int width, const int height, const int cornerRadius,
                                  bool roundTopLeft, bool roundTopRight, bool roundBottomLeft, bool roundBottomRight,
                                  const Color color) const {
#if (FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3) || defined(XP_HOME_BAND_TEST)
  if (recordingPlan()) {
    recordShape(XP_UI_FILL, x, y, width, height, color, 0, cornerRadius,
                roundTopLeft | (roundTopRight << 1) | (roundBottomLeft << 2) | (roundBottomRight << 3));
    return;
  }
#endif
  if (width <= 0 || height <= 0) {
    return;
  }

  // Assume if we're not rounding all corners then we are only rounding one side
  const int roundedSides = (!roundTopLeft || !roundTopRight || !roundBottomLeft || !roundBottomRight) ? 1 : 2;
  const int maxRadius = std::min({cornerRadius, width / roundedSides, height / roundedSides});
  if (maxRadius <= 0) {
    fillRectDither(x, y, width, height, color);
    return;
  }

  const int horizontalWidth = width - 2 * maxRadius;
  if (horizontalWidth > 0) {
    fillRectDither(x + maxRadius + 1, y, horizontalWidth - 2, height, color);
  }

  const int leftFillTop = y + (roundTopLeft ? (maxRadius + 1) : 0);
  const int leftFillBottom = y + height - 1 - (roundBottomLeft ? (maxRadius + 1) : 0);
  if (leftFillBottom >= leftFillTop) {
    fillRectDither(x, leftFillTop, maxRadius + 1, leftFillBottom - leftFillTop + 1, color);
  }

  const int rightFillTop = y + (roundTopRight ? (maxRadius + 1) : 0);
  const int rightFillBottom = y + height - 1 - (roundBottomRight ? (maxRadius + 1) : 0);
  if (rightFillBottom >= rightFillTop) {
    fillRectDither(x + width - maxRadius - 1, rightFillTop, maxRadius + 1, rightFillBottom - rightFillTop + 1, color);
  }

  auto fillArcTemplated = [this](int maxRadius, int cx, int cy, int xDir, int yDir, Color color) {
    switch (color) {
      case Color::Clear:
        break;
      case Color::Black:
        fillArc<Color::Black>(maxRadius, cx, cy, xDir, yDir);
        break;
      case Color::White:
        fillArc<Color::White>(maxRadius, cx, cy, xDir, yDir);
        break;
      case Color::LightGray:
        fillArc<Color::LightGray>(maxRadius, cx, cy, xDir, yDir);
        break;
      case Color::DarkGray:
        fillArc<Color::DarkGray>(maxRadius, cx, cy, xDir, yDir);
        break;
    }
  };

  if (roundTopLeft) {
    fillArcTemplated(maxRadius, x + maxRadius, y + maxRadius, -1, -1, color);
  }

  if (roundTopRight) {
    fillArcTemplated(maxRadius, x + width - maxRadius - 1, y + maxRadius, 1, -1, color);
  }

  if (roundBottomRight) {
    fillArcTemplated(maxRadius, x + width - maxRadius - 1, y + height - maxRadius - 1, 1, 1, color);
  }

  if (roundBottomLeft) {
    fillArcTemplated(maxRadius, x + maxRadius, y + height - maxRadius - 1, -1, 1, color);
  }
}

void GfxRenderer::drawImage(const uint8_t bitmap[], const int x, const int y, const int width, const int height) const {
  int rotatedX = 0;
  int rotatedY = 0;
  rotateCoordinates(orientation, x, y, &rotatedX, &rotatedY, panelWidth, panelHeight);
  // Rotate origin corner
  switch (orientation) {
    case Portrait:
      rotatedY -= height - 1;
      break;
    case PortraitInverted:
      rotatedX -= width - 1;
      break;
    case LandscapeClockwise:
      rotatedY -= height - 1;
      rotatedX -= width - 1;
      break;
    case LandscapeCounterClockwise:
      break;
  }
#if (FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3) || defined(XP_HOME_BAND_TEST)
  if (recordingPlan()) {
    if (rotatedX < 0 || rotatedY < 0 || width <= 0 || height <= 0) return;
    XpPlanImage image{bitmap,
                      {static_cast<int16_t>(rotatedX), static_cast<int16_t>(rotatedY), static_cast<int16_t>(width),
                       static_cast<int16_t>(height)},
                      static_cast<uint16_t>(width),
                      static_cast<uint16_t>(height),
                      0,
                      0,
                      4};
    xp_ui_plan_image(&recorder_->plan, &image, {0, 0, panelWidth, panelHeight}, LandscapeCounterClockwise,
                     esp_ptr_in_drom(bitmap));
    return;
  }
#endif
  // The SDK rotates the placement only. The bitmap itself stays in physical row order.
  if (_stripActive) {
    if (rotatedX < 0 || rotatedY < 0) return;
    const int first = std::max<int>(rotatedY, _stripY0);
    const int end = std::min(rotatedY + height, _stripY0 + _stripRows);
    const int columns = std::min(width, static_cast<int>(panelWidth) - rotatedX);
    for (int row = first; row < end; ++row) {
      const auto* src = bitmap + (row - rotatedY) * ((width + 7) / 8);
      auto* dst = _stripBuf + (row - _stripY0) * panelWidthBytes;
      for (int col = 0; col < columns; ++col) {
        const int xPhysical = rotatedX + col;
        const auto mask = static_cast<uint8_t>(0x80u >> (xPhysical & 7));
        if (src[col / 8] & (0x80u >> (col & 7)))
          dst[xPhysical / 8] |= mask;
        else
          dst[xPhysical / 8] &= static_cast<uint8_t>(~mask);
      }
    }
    return;
  }
  display.drawImage(bitmap, rotatedX, rotatedY, width, height);
}

void GfxRenderer::drawIcon(const uint8_t bitmap[], const int x, const int y, const int size) const {
#if (FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3) || defined(XP_HOME_BAND_TEST)
  if (recordingPlan()) {
    XpPlanImage image{
        bitmap,
        {static_cast<int16_t>(x), static_cast<int16_t>(y), static_cast<int16_t>(size), static_cast<int16_t>(size)},
        static_cast<uint16_t>(size),
        static_cast<uint16_t>(size),
        0,
        1,
        1};
    recordUiImage(image);
    return;
  }
#endif
#if FREEINK_BAND_ONLY
  if (!_stripActive) return;
#endif
  // Plot the icon pixel-by-pixel through drawPixel (which applies the orientation
  // transform) instead of the byte-aligned framebuffer blit. The blit snaps the
  // icon's position to 8px (one byte) along the rotated axis, which prevents it
  // from aligning with adjacent text; per-pixel plotting is pixel-precise.
  // Icons are square and 1bpp (MSB-first, bit==0 = ink). The (size-1-row, col)
  // mapping reproduces the Portrait orientation the blit produced; drawIcon is
  // only called by the UI themes, which all render in forced Portrait.
  const int rowBytes = (size + 7) / 8;
  for (int row = 0; row < size; row++) {
    const int px = x + (size - 1 - row);
    if (px < clipLeft_ || px >= clipRight_) continue;
    // The row's two ends bound its physical pixels: rotation is rigid.
    int ax, ay, bx, by;
    rotateCoordinates(orientation, px, y, &ax, &ay, panelWidth, panelHeight);
    rotateCoordinates(orientation, px, y + size - 1, &bx, &by, panelWidth, panelHeight);
    const bool inPanel = std::min(ax, bx) >= 0 && std::max(ax, bx) < panelWidth && std::min(ay, by) >= 0 &&
                         std::max(ay, by) < panelHeight;
    // A band covers few icon rows. Skip a row when drawPixel would drop all of it at the strip check.
    if (inPanel && _stripActive && (std::max(ay, by) < _stripY0 || std::min(ay, by) >= _stripY0 + _stripRows)) continue;
    // A row on one physical row, fully inside clip, panel and strip: write the bits drawPixel would write.
    if (inPanel && ay == by && y >= clipTop_ && y + size <= clipBottom_) {
      uint8_t* target = _stripActive ? _stripBuf + static_cast<uint32_t>(ay - _stripY0) * panelWidthBytes
                                     : frameBuffer + static_cast<uint32_t>(ay) * panelWidthBytes;
      const int step = bx < ax ? -1 : 1;
      for (int col = 0, phyX = ax; col < size; col++, phyX += step) {
        if (((bitmap[row * rowBytes + (col >> 3)] >> (7 - (col & 7))) & 1) == 0)
          target[phyX >> 3] &= static_cast<uint8_t>(~(0x80u >> (phyX & 7)));
      }
      continue;
    }
    for (int col = 0; col < size; col++) {
      const uint8_t byte = bitmap[row * rowBytes + (col >> 3)];
      const bool ink = ((byte >> (7 - (col & 7))) & 1) == 0;
      if (ink) {
        drawPixel(px, y + col, true);
      }
    }
  }
}

#if (FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3) || defined(XP_HOME_BAND_TEST)
// Match the public draw signatures so the ordinary BMP routes can tail-call the recorder.
[[gnu::noinline]] bool GfxRenderer::recordBitmap1Bit(const Bitmap& bitmap, int x, int y, int maxWidth,
                                                     int maxHeight) const {
  const bool ready = stageBitmap(bitmap, x, y, maxWidth, maxHeight, 0, 0, false, true);
  if (!ready) xp_ui_plan_refuse(&recorder_->plan);
  return ready;
}

[[gnu::noinline]] bool GfxRenderer::recordBitmap(const Bitmap& bitmap, int x, int y, int maxWidth, int maxHeight,
                                                 float cropX, float cropY, bool whiteAsTransparent) const {
  const bool ready = stageBitmap(bitmap, x, y, maxWidth, maxHeight, cropX, cropY, whiteAsTransparent, false);
  if (!ready) xp_ui_plan_refuse(&recorder_->plan);
  return ready;
}

bool GfxRenderer::stageBitmap(const Bitmap& bitmap, int x, int y, int maxWidth, int maxHeight, float cropX, float cropY,
                              bool whiteAsTransparent, bool oneBit) const {
  const int width = bitmap.getWidth(), height = bitmap.getHeight();
  if (width <= 0 || height <= 0 || cropX < 0 || cropY < 0 || cropX >= 1 || cropY >= 1) return false;
  const int skipX = std::floor(width * cropX / 2.0f), skipY = std::floor(height * cropY / 2.0f);
  float scale = 1;
  if (maxWidth > 0) scale = std::min(scale, maxWidth / ((1.0f - cropX) * width));
  if (maxHeight > 0) scale = std::min(scale, maxHeight / ((1.0f - cropY) * height));
  const auto mapped = [scale](int v) { return static_cast<int>(std::floor(v * scale)); };
  const int left = std::max({0, x, clipLeft_}), top = std::max({0, y, clipTop_});
  const int right = std::min({getScreenWidth(), clipRight_, x + mapped(width - 2 * skipX - 1) + 1});
  const int bottom = std::min({getScreenHeight(), clipBottom_, y + mapped(height - 2 * skipY - 1) + 1});
  const bool visible = left < right && top < bottom;
  const XpUiRect rect{static_cast<int16_t>(left), static_cast<int16_t>(top), static_cast<int16_t>(right - left),
                      static_cast<int16_t>(bottom - top)};
  const bool mono = oneBit || renderMode == BW;
  uint8_t* black = visible ? xp_ui_plan_stage_mask(&recorder_->plan, rect, orientation, false) : nullptr;
  uint8_t* white = visible && !mono ? xp_ui_plan_stage_mask(&recorder_->plan, rect, orientation, true) : nullptr;
  if (visible && (!black || (!mono && !white))) return false;
  const int stride = (rect.w + 7) / 8;
  const size_t unpacked = (static_cast<size_t>(width) + 3) / 4;
  const size_t scratchBytes = unpacked + bitmap.getRowBytes();
  if (!xp_ui_plan_workspace(&recorder_->plan, scratchBytes + 8)) return false;
  auto scratch = makeUniqueNoThrow<uint8_t[]>(scratchBytes);
  if (!scratch) return false;
  for (int row = 0; row < height - skipY; ++row) {
    const int dy = y + mapped((bitmap.isTopDown() ? row : height - 1 - row) - skipY);
    if (!oneBit && bitmap.isTopDown() && dy >= getScreenHeight()) break;
    if (bitmap.readNextRow(scratch.get(), scratch.get() + unpacked) != BmpReaderError::Ok) return false;
    if (!visible || row < skipY || dy < top || dy >= bottom) continue;
    for (int col = skipX; col < width - skipX; ++col) {
      const int dx = x + mapped(col - skipX);
      if (dx >= right) break;
      if (dx < left) continue;
      const auto value = static_cast<uint8_t>((scratch[col / 4] >> (6 - 2 * (col % 4))) & 3);
      if (whiteAsTransparent && value == 3) continue;
      const auto pixel = mono ? GrayPlanePixel{value < 3, true}
                              : grayPlanePixel(value, renderMode == GRAYSCALE_MSB, absoluteGrayPlanes);
      if (!pixel.write) continue;
      const int offset = (dy - top) * stride + (dx - left) / 8;
      const auto mask = static_cast<uint8_t>(0x80 >> ((dx - left) & 7));
      if (pixel.black) {
        black[offset] |= mask;
        if (white) white[offset] &= ~mask;
      } else {
        black[offset] &= ~mask;
        white[offset] |= mask;
      }
    }
  }
  return true;
}
#endif

#if CROSSPOINT_ACCELERATED_IMAGES
namespace {
imagePacked::Writer makeImagePackedWriter(const GfxRenderer& renderer, int width, int imageX, int first, int end,
                                          bool monochrome, bool transparent, bool enabled) {
  glyphBitmap::Target target{renderer.getWriteTarget(),  renderer.getDisplayWidth(), renderer.getDisplayWidthBytes(),
                             renderer.getWriteOriginY(), renderer.getWriteRows(),    {}};
  auto& frame = target.frame;
  const auto orientation = renderer.getOrientation();
  const int w = renderer.getDisplayWidth(), h = renderer.getDisplayHeight();
  rotateCoordinates(orientation, imageX, 0, &frame.x, &frame.y, w, h);
  int px, py;
  rotateCoordinates(orientation, imageX + 1, 0, &px, &py, w, h);
  frame.dxX = px - frame.x;
  frame.dxY = py - frame.y;
  rotateCoordinates(orientation, imageX, 1, &px, &py, w, h);
  frame.dyX = px - frame.x;
  frame.dyY = py - frame.y;
  const auto clip = renderer.getClipRect();
  first = std::max({first, -imageX, clip[0] - imageX});
  end = std::min({end, renderer.getScreenWidth() - imageX, clip[0] + clip[2] - imageX});
  const auto mode = renderer.getRenderMode();
  auto plane = glyphBitmap::Plane::BW;
  if (!monochrome) {
    switch (mode) {
      case GfxRenderer::BW:
        break;
      case GfxRenderer::GRAYSCALE_LSB:
        plane = glyphBitmap::Plane::GrayLSB;
        break;
      case GfxRenderer::GRAYSCALE_MSB:
        plane = glyphBitmap::Plane::GrayMSB;
        break;
      default:
        enabled = false;
        break;
    }
  }
  return imagePacked::Writer(target, width, first, end, std::max(0, clip[1]),
                             std::min(renderer.getScreenHeight(), clip[1] + clip[3]), plane,
                             renderer.grayPlanesAreAbsolute(), transparent, enabled);
}
}  // namespace
#endif

bool GfxRenderer::drawBitmap(const Bitmap& bitmap, const int x, const int y, const int maxWidth, const int maxHeight,
                             const float cropX, const float cropY, const bool whiteAsTransparent) const {
  if (fontCacheManager_ && fontCacheManager_->isScanning()) return false;
  // For 1-bit bitmaps, use optimized 1-bit rendering path (no crop support for 1-bit)
  if (bitmap.is1Bit() && cropX == 0.0f && cropY == 0.0f) {
    return drawBitmap1Bit(bitmap, x, y, maxWidth, maxHeight);
  }

#if (FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3) || defined(XP_HOME_BAND_TEST)
  if (recordingPlan()) return recordBitmap(bitmap, x, y, maxWidth, maxHeight, cropX, cropY, whiteAsTransparent);
#endif

  float scale = 1.0f;
  bool isScaled = false;
  int cropPixX = std::floor(bitmap.getWidth() * cropX / 2.0f);
  int cropPixY = std::floor(bitmap.getHeight() * cropY / 2.0f);
  LOG_DBG("GFX", "Cropping %dx%d by %dx%d pix, is %s", bitmap.getWidth(), bitmap.getHeight(), cropPixX, cropPixY,
          bitmap.isTopDown() ? "top-down" : "bottom-up");

  const float croppedWidth = (1.0f - cropX) * static_cast<float>(bitmap.getWidth());
  const float croppedHeight = (1.0f - cropY) * static_cast<float>(bitmap.getHeight());
  bool hasTargetBounds = false;
  float fitScale = 1.0f;

  if (maxWidth > 0 && croppedWidth > 0.0f) {
    fitScale = static_cast<float>(maxWidth) / croppedWidth;
    hasTargetBounds = true;
  }

  if (maxHeight > 0 && croppedHeight > 0.0f) {
    const float heightScale = static_cast<float>(maxHeight) / croppedHeight;
    fitScale = hasTargetBounds ? std::min(fitScale, heightScale) : heightScale;
    hasTargetBounds = true;
  }

  if (hasTargetBounds && fitScale < 1.0f) {
    scale = fitScale;
    isScaled = true;
  }
  LOG_DBG("GFX", "Scaling by %f - %s", scale, isScaled ? "scaled" : "not scaled");

  // Calculate output row size (2 bits per pixel, packed into bytes)
  // IMPORTANT: Use int, not uint8_t, to avoid overflow for images > 1020 pixels wide
  const int outputRowSize = (bitmap.getWidth() + 3) / 4;
  const auto rowBytesSize = static_cast<size_t>(bitmap.getRowBytes());
  auto rowScratch = makeUniqueNoThrow<uint8_t[]>(static_cast<size_t>(outputRowSize) + rowBytesSize);
  if (!rowScratch) {
    LOG_ERR("GFX", "!! Failed to allocate BMP row buffers");

    return false;
  }

  auto* outputRow = rowScratch.get();
  auto* rowBytes = rowScratch.get() + outputRowSize;

#if CROSSPOINT_ACCELERATED_IMAGES
  bool canPack = !isScaled;
  auto packed = makeImagePackedWriter(*this, bitmap.getWidth(), x - cropPixX, cropPixX, bitmap.getWidth() - cropPixX,
                                      false, whiteAsTransparent, canPack);
#endif
  for (int bmpY = 0; bmpY < (bitmap.getHeight() - cropPixY); bmpY++) {
    // The BMP's (0, 0) is the bottom-left corner (if the height is positive, top-left if negative).
    // Screen's (0, 0) is the top-left corner.
    int screenY = -cropPixY + (bitmap.isTopDown() ? bmpY : bitmap.getHeight() - 1 - bmpY);
    if (isScaled) {
      screenY = std::floor(screenY * scale);
    }
    screenY += y;  // the offset should not be scaled
    if (bitmap.isTopDown() && screenY >= getScreenHeight()) break;

    if (bitmap.readNextRow(outputRow, rowBytes) != BmpReaderError::Ok) {
      LOG_ERR("GFX", "Failed to read row %d from bitmap", bmpY);

      return false;
    }

    if (screenY < 0 || screenY >= getScreenHeight()) {
      continue;
    }

    if (bmpY < cropPixY) {
      // Skip the row if it's outside the crop area
      continue;
    }

#if CROSSPOINT_ACCELERATED_IMAGES
    if (packed.writeRow(outputRow, screenY)) continue;
#endif
    for (int bmpX = cropPixX; bmpX < bitmap.getWidth() - cropPixX; bmpX++) {
      int screenX = bmpX - cropPixX;
      if (isScaled) {
        screenX = std::floor(screenX * scale);
      }
      screenX += x;  // the offset should not be scaled
      if (screenX >= getScreenWidth()) {
        break;
      }
      if (screenX < 0) {
        continue;
      }

      const uint8_t val = outputRow[bmpX / 4] >> (6 - ((bmpX * 2) % 8)) & 0x3;
      if (whiteAsTransparent && val == 3) continue;

      if (renderMode == BW && val < 3) {
        drawPixel(screenX, screenY);
      } else if (renderMode == GRAYSCALE_LSB || renderMode == GRAYSCALE_MSB) {
        const auto pixel = grayPlanePixel(val, renderMode == GRAYSCALE_MSB, absoluteGrayPlanes);
        if (pixel.write) drawPixel(screenX, screenY, pixel.black);
      }
    }
  }

  const int sourceWidth = bitmap.getWidth() - cropPixX * 2;
  const int sourceHeight = bitmap.getHeight() - cropPixY * 2;
  const int renderedWidth = isScaled ? static_cast<int>(std::floor((sourceWidth - 1) * scale)) + 1 : sourceWidth;
  const int renderedHeight = isScaled ? static_cast<int>(std::floor((sourceHeight - 1) * scale)) + 1 : sourceHeight;
#if CROSSPOINT_ACCELERATED_IMAGES
  packed.flush();
#endif
  preserveImagePolarity(x, y, renderedWidth, renderedHeight);
  return true;
}

bool GfxRenderer::drawBitmap1Bit(const Bitmap& bitmap, const int x, const int y, const int maxWidth,
                                 const int maxHeight) const {
#if (FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3) || defined(XP_HOME_BAND_TEST)
  if (recordingPlan()) return recordBitmap1Bit(bitmap, x, y, maxWidth, maxHeight);
#endif
  float scale = 1.0f;
  bool isScaled = false;
  if (maxWidth > 0 && bitmap.getWidth() > maxWidth) {
    scale = static_cast<float>(maxWidth) / static_cast<float>(bitmap.getWidth());
    isScaled = true;
  }
  if (maxHeight > 0 && bitmap.getHeight() > maxHeight) {
    scale = std::min(scale, static_cast<float>(maxHeight) / static_cast<float>(bitmap.getHeight()));
    isScaled = true;
  }

  // For 1-bit BMP, output is still 2-bit packed (for consistency with readNextRow)
  const int outputRowSize = (bitmap.getWidth() + 3) / 4;
  const auto rowBytesSize = static_cast<size_t>(bitmap.getRowBytes());
  auto rowScratch = makeUniqueNoThrow<uint8_t[]>(static_cast<size_t>(outputRowSize) + rowBytesSize);
  if (!rowScratch) {
    LOG_ERR("GFX", "!! Failed to allocate 1-bit BMP row buffers");

    return false;
  }

  auto* outputRow = rowScratch.get();
  auto* rowBytes = rowScratch.get() + outputRowSize;

#if CROSSPOINT_ACCELERATED_IMAGES
  bool canPack = !isScaled;
  auto packed = makeImagePackedWriter(*this, bitmap.getWidth(), x, 0, bitmap.getWidth(), true, true, canPack);
#endif
  for (int bmpY = 0; bmpY < bitmap.getHeight(); bmpY++) {
    // Read rows sequentially using readNextRow
    if (bitmap.readNextRow(outputRow, rowBytes) != BmpReaderError::Ok) {
      LOG_ERR("GFX", "Failed to read row %d from 1-bit bitmap", bmpY);

      return false;
    }

    // Calculate screen Y based on whether BMP is top-down or bottom-up
    const int bmpYOffset = bitmap.isTopDown() ? bmpY : bitmap.getHeight() - 1 - bmpY;
    int screenY = y + (isScaled ? static_cast<int>(std::floor(bmpYOffset * scale)) : bmpYOffset);
    if (screenY >= getScreenHeight()) {
      continue;  // Continue reading to keep row counter in sync
    }
    if (screenY < 0) {
      continue;
    }

#if CROSSPOINT_ACCELERATED_IMAGES
    if (packed.writeRow(outputRow, screenY)) continue;
#endif
    for (int bmpX = 0; bmpX < bitmap.getWidth(); bmpX++) {
      int screenX = x + (isScaled ? static_cast<int>(std::floor(bmpX * scale)) : bmpX);
      if (screenX >= getScreenWidth()) {
        break;
      }
      if (screenX < 0) {
        continue;
      }

      // Get 2-bit value (result of readNextRow quantization)
      const uint8_t val = outputRow[bmpX / 4] >> (6 - ((bmpX * 2) % 8)) & 0x3;

      // For 1-bit source: 0 or 1 -> map to black (0,1,2) or white (3)
      // val < 3 means black pixel (draw it)
      if (val < 3) {
        drawPixel(screenX, screenY, true);
      }
      // White pixels (val == 3) are not drawn (leave background)
    }
  }

  const int renderedWidth =
      isScaled ? static_cast<int>(std::floor((bitmap.getWidth() - 1) * scale)) + 1 : bitmap.getWidth();
  const int renderedHeight =
      isScaled ? static_cast<int>(std::floor((bitmap.getHeight() - 1) * scale)) + 1 : bitmap.getHeight();
#if CROSSPOINT_ACCELERATED_IMAGES
  packed.flush();
#endif
  preserveImagePolarity(x, y, renderedWidth, renderedHeight);
  return true;
}

void GfxRenderer::preserveImagePolarity(const int x, const int y, const int width, const int height) const {
  if (renderMode != BW || !display.isInverted() || skipImageStrip() || !frameBuffer || width <= 0 || height <= 0) {
    return;
  }

  const int lx0 = std::max(x, clipLeft_);
  const int ly0 = std::max(y, clipTop_);
  const int lx1 = std::min(x + width, clipRight_);
  const int ly1 = std::min(y + height, clipBottom_);
  if (lx0 >= lx1 || ly0 >= ly1) return;

  int ax, ay, bx, by;
  rotateCoordinates(orientation, lx0, ly0, &ax, &ay, panelWidth, panelHeight);
  rotateCoordinates(orientation, lx1 - 1, ly1 - 1, &bx, &by, panelWidth, panelHeight);

  int left = std::max(0, std::min(ax, bx));
  int right = std::min(static_cast<int>(panelWidth) - 1, std::max(ax, bx));
  int top = std::max(imageOrigin(), std::min(ay, by));
  int bottom = std::min(imageEnd() - 1, std::max(ay, by));
  if (left > right || top > bottom) return;

  for (int row = top; row <= bottom; row++) {
    uint8_t* rowData = imageBuffer() + static_cast<uint32_t>(row - imageOrigin()) * panelWidthBytes;
    int col = left;
    while (col <= right && (col & 7) != 0) {
      rowData[col >> 3] ^= static_cast<uint8_t>(0x80U >> (col & 7));
      col++;
    }
    while (col + 7 <= right) {
      rowData[col >> 3] ^= 0xFF;
      col += 8;
    }
    while (col <= right) {
      rowData[col >> 3] ^= static_cast<uint8_t>(0x80U >> (col & 7));
      col++;
    }
  }
}

void GfxRenderer::fillPolygon(const int* xPoints, const int* yPoints, int numPoints, bool state) const {
  if (numPoints < 3) return;

#if (FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3) || defined(XP_HOME_BAND_TEST)
  if (recordingPlan() && numPoints == 3) {
    XpPlanTriangle triangle{};
    for (int i = 0; i < 3; ++i) {
      triangle.xy[i * 2] = xPoints[i];
      triangle.xy[i * 2 + 1] = yPoints[i];
    }
    xp_ui_plan_triangle(&recorder_->plan, triangle, {clipLeft_, clipTop_, clipRight_, clipBottom_}, orientation,
                        !state);
    return;
  }
#endif
  // Find bounding box
  int minY = yPoints[0], maxY = yPoints[0];
  for (int i = 1; i < numPoints; i++) {
    if (yPoints[i] < minY) minY = yPoints[i];
    if (yPoints[i] > maxY) maxY = yPoints[i];
  }

  // Clip to screen
  if (minY < 0) minY = 0;
  if (maxY >= getScreenHeight()) maxY = getScreenHeight() - 1;

  // Allocate node buffer for scanline algorithm
  auto nodeX = makeUniqueNoThrow<int[]>(numPoints);
  if (!nodeX) {
    LOG_ERR("GFX", "!! Failed to allocate polygon node buffer");
    return;
  }

  // Scanline fill algorithm
  for (int scanY = minY; scanY <= maxY; scanY++) {
    int nodes = 0;

    // Find all intersection points with edges
    int j = numPoints - 1;
    for (int i = 0; i < numPoints; i++) {
      if ((yPoints[i] < scanY && yPoints[j] >= scanY) || (yPoints[j] < scanY && yPoints[i] >= scanY)) {
        // Calculate X intersection using fixed-point to avoid float
        int dy = yPoints[j] - yPoints[i];
        if (dy != 0) {
          nodeX[nodes++] = xPoints[i] + (scanY - yPoints[i]) * (xPoints[j] - xPoints[i]) / dy;
        }
      }
      j = i;
    }

    // Sort nodes by X
    std::sort(nodeX.get(), nodeX.get() + nodes);

    // Fill between pairs of nodes
    for (int i = 0; i < nodes - 1; i += 2) {
      int startX = nodeX[i];
      int endX = nodeX[i + 1];

      // Clip to screen
      if (startX < 0) startX = 0;
      if (endX >= getScreenWidth()) endX = getScreenWidth() - 1;

      // Draw horizontal line
      for (int x = startX; x <= endX; x++) {
        drawPixel(x, scanY, state);
      }
    }
  }
}

// For performance measurement (using static to allow "const" methods)
static unsigned long start_ms = 0;

void GfxRenderer::beginCanvasClear() const {
  start_ms = millis();
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (!_stripActive) publishPresentation(nullptr);
#endif
}

void GfxRenderer::clearScreen(const uint8_t color) const {
#if (FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3) || defined(XP_HOME_BAND_TEST)
  if (recordingPlan()) {
    xp_ui_plan_clear(&recorder_->plan, color);
    return;
  }
#endif
  beginCanvasClear();
  if (_stripActive) {
    // Clear only the active band's scratch, not the shared framebuffer.
    memset(_stripBuf, color, static_cast<size_t>(panelWidthBytes) * _stripRows);
    return;
  }
  if (frameBuffer) display.clearScreen(color);
}

void GfxRenderer::beginStripTarget(uint8_t* scratch, int stripY0, int stripRows) const {
  // Band is caller-guaranteed in-bounds (the reader's grayscale loop computes
  // it); assert catches future misuse in debug before it mis-renders or wraps
  // the downstream uint16_t cast in writeGrayscalePlaneStrip.
  assert(scratch != nullptr && stripRows > 0 && stripY0 >= 0 && stripY0 <= static_cast<int>(panelHeight) - stripRows);
#if FREEINK_BAND_ONLY
  if (stripRows >= panelHeight) {
    endStripTarget();
    return;
  }
#endif
  _stripBuf = scratch;
  _stripY0 = stripY0;
  _stripRows = stripRows;
  _stripActive = true;
}

void GfxRenderer::endStripTarget() const {
  _stripActive = false;
  _stripBuf = nullptr;
  _stripY0 = 0;
  _stripRows = 0;
}

bool GfxRenderer::glyphIntersectsStrip(int x0, int y0, int x1, int y1) const {
  if (!_stripActive) {
    return true;
  }
  // Rotate the two opposite bbox corners to physical coords. For 90-degree
  // orientations the physical bbox stays axis-aligned, so min/max of the two
  // rotated corners' Y bounds the glyph's physical y-extent.
  int ax, ay, bx, by;
  rotateCoordinates(orientation, x0, y0, &ax, &ay, panelWidth, panelHeight);
  rotateCoordinates(orientation, x1, y1, &bx, &by, panelWidth, panelHeight);
  const int minY = ay < by ? ay : by;
  const int maxY = ay > by ? ay : by;
  return !(maxY < _stripY0 || minY >= _stripY0 + _stripRows);
}

void GfxRenderer::invertScreen() const {
#if FREEINK_BAND_ONLY
  return;
#endif
  for (uint32_t i = 0, size = getBufferSize(); i < size; i++) {
    frameBuffer[i] = ~frameBuffer[i];
  }
}

HalDisplay::RefreshMode GfxRenderer::applyPromotedRefresh(const HalDisplay::RefreshMode refreshMode) const {
  if (!promotedRefreshPending_) return refreshMode;
  promotedRefreshPending_ = false;
  return promotedRefresh_;
}

void GfxRenderer::displayBuffer(HalDisplay::RefreshMode refreshMode) const {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  publishPresentation(nullptr);
#endif
  auto elapsed = millis() - start_ms;
  LOG_DBG("GFX", "Time = %lu ms from clearScreen to displayBuffer", elapsed);
  refreshMode = applyPromotedRefresh(refreshMode);
  display.displayBuffer(refreshMode, fadingFix);
}

AlignedMemRect GfxRenderer::alignedWindow(int x, int y, int width, int height) const {
  return screenRectToAlignedMemRect(orientation, x, y, width, height, panelWidth, panelHeight);
}

void GfxRenderer::displayWindow(int x, int y, int width, int height) const {
  if (promotedRefreshPending_) {
    displayBuffer();
    return;
  }
  const auto mem = alignedWindow(x, y, width, height);
#if FREEINK_BAND_ONLY
  if (!mem.valid || !display.supportsProgressWindow()) {
    displayBuffer(HalDisplay::FAST_REFRESH);
    return;
  }
  publishPresentation(nullptr);
#endif
  if (mem.valid) display.displayWindow(mem.x, mem.y, mem.w, mem.h, fadingFix);
}

void GfxRenderer::displayBufferAsync(HalDisplay::RefreshMode refreshMode) const {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  publishPresentation(nullptr);
#endif
  refreshMode = applyPromotedRefresh(refreshMode);
  // The async path has no turn-off-screen hook, which the sunlight fading fix
  // relies on; keep those users on the blocking path.
  if (fadingFix) {
    display.displayBuffer(refreshMode, fadingFix);
  } else {
    display.displayBufferAsync(refreshMode);
  }
}

void GfxRenderer::waitRefreshComplete() const { display.waitRefreshComplete(); }

bool GfxRenderer::supportsAsyncRefresh() const { return !fadingFix && display.supportsAsyncRefresh(); }

HalDisplay::GrayscaleCapabilities GfxRenderer::grayscaleCapabilities(HalDisplay::GrayscaleMode mode) const {
  auto caps = display.grayscaleCapabilities(mode);
  if (fadingFix) caps.asyncBase = false;
  return caps;
}

bool GfxRenderer::supportsAsyncGrayscaleBase() const { return grayscaleCapabilities().asyncBase; }

size_t GfxRenderer::readFramebufferRegion(int x, int y, int w, int h, uint8_t* dst, size_t dstCapacity) const {
#if FREEINK_BAND_ONLY
  return 0;
#endif
  if (dst == nullptr || w <= 0 || h <= 0) return 0;

  const AlignedMemRect mem = screenRectToAlignedMemRect(orientation, x, y, w, h, panelWidth, panelHeight);
  if (!mem.valid) return 0;

  const size_t rowBytes = mem.w / 8;  // exact: mem.w is a multiple of 8
  const size_t needed = rowBytes * mem.h;
  if (needed > dstCapacity) return 0;

  for (uint16_t row = 0; row < mem.h; ++row) {
    const uint8_t* srcRow = frameBuffer + (static_cast<uint32_t>(mem.y + row) * panelWidthBytes) + (mem.x / 8);
    uint8_t* dstRow = dst + (static_cast<size_t>(row) * rowBytes);
    memcpy(dstRow, srcRow, rowBytes);
  }
  return needed;
}

void GfxRenderer::writeFramebufferRegion(int x, int y, int w, int h, const uint8_t* src) {
#if FREEINK_BAND_ONLY
  return;
#endif
  if (src == nullptr || w <= 0 || h <= 0) return;

  const AlignedMemRect mem = screenRectToAlignedMemRect(orientation, x, y, w, h, panelWidth, panelHeight);
  if (!mem.valid) return;

  const size_t rowBytes = mem.w / 8;  // exact: mem.w is a multiple of 8

  for (uint16_t row = 0; row < mem.h; ++row) {
    const uint8_t* srcRow = src + (static_cast<size_t>(row) * rowBytes);
    uint8_t* dstRow = frameBuffer + (static_cast<uint32_t>(mem.y + row) * panelWidthBytes) + (mem.x / 8);
    memcpy(dstRow, srcRow, rowBytes);
  }
}

std::string GfxRenderer::truncatedText(const int fontId, const char* text, const int maxWidth,
                                       const EpdFontFamily::Style style) const {
  if (!text || maxWidth <= 0) return "";

  std::string item = text;
  // U+2026 HORIZONTAL ELLIPSIS (UTF-8: 0xE2 0x80 0xA6)
  const char* ellipsis = "\xe2\x80\xa6";
  int textWidth = getTextWidth(fontId, item.c_str(), style);
  if (textWidth <= maxWidth) {
    // Text fits, return as is
    return item;
  }

  size_t charCount = 0;
  for (const unsigned char c : item) {
    if ((c & 0xC0) != 0x80) ++charCount;
  }

  std::string candidate;
  candidate.reserve(item.size() + 3);
  const auto setCandidate = [&](const size_t characterCount) {
    size_t end = 0;
    for (size_t count = 0; end < item.size() && count < characterCount; ++count) {
      ++end;
      while (end < item.size() && (static_cast<unsigned char>(item[end]) & 0xC0) == 0x80) ++end;
    }
    candidate.assign(item.data(), end);
    candidate += ellipsis;
  };

  // Binary search avoids repeatedly measuring nearly the entire long title.
  size_t low = 0;
  size_t high = charCount;
  while (low < high) {
    const size_t mid = low + (high - low + 1) / 2;
    setCandidate(mid);
    if (getTextWidth(fontId, candidate.c_str(), style) < maxWidth) {
      low = mid;
    } else {
      high = mid - 1;
    }
  }

  setCandidate(low);
  return candidate;
}

std::vector<std::string> GfxRenderer::wrappedText(const int fontId, const char* text, const int maxWidth,
                                                  const int maxLines, const EpdFontFamily::Style style) const {
  std::vector<std::string> lines;

  if (!text || maxWidth <= 0 || maxLines <= 0) return lines;

  std::string remaining = text;
  std::string currentLine;

  while (!remaining.empty()) {
    if (static_cast<int>(lines.size()) == maxLines - 1) {
      // Last available line: combine any word already started on this line with
      // the rest of the text, then let truncatedText fit it with an ellipsis.
      std::string lastContent = currentLine.empty() ? remaining : currentLine + " " + remaining;
      lines.push_back(truncatedText(fontId, lastContent.c_str(), maxWidth, style));
      return lines;
    }

    // Find next word
    size_t spacePos = remaining.find(' ');
    std::string word;

    if (spacePos == std::string::npos) {
      word = remaining;
      remaining.clear();
    } else {
      word = remaining.substr(0, spacePos);
      remaining.erase(0, spacePos + 1);
    }

    std::string testLine = currentLine.empty() ? word : currentLine + " " + word;

    if (getTextWidth(fontId, testLine.c_str(), style) <= maxWidth) {
      currentLine = testLine;
    } else if (!currentLine.empty()) {
      lines.push_back(currentLine);
      currentLine.clear();
      // Requeue the word instead of deciding its fate here: the loop top then
      // applies the last-line ellipsis or the overlong split with the correct
      // remaining line budget.
      remaining = remaining.empty() ? word : word + " " + remaining;
    } else {
      // Single word wider than the line — a no-space filename or a CJK run,
      // which has no space boundaries at all. Hard-split at the widest UTF-8
      // prefix that fits (never below one codepoint, so the loop advances) and
      // requeue the rest to keep wrapping.
      size_t fit = 0;
      while (fit < word.size()) {
        size_t next = fit + 1;
        while (next < word.size() && (static_cast<unsigned char>(word[next]) & 0xC0) == 0x80) next++;
        if (fit > 0 && getTextWidth(fontId, word.substr(0, next).c_str(), style) > maxWidth) break;
        fit = next;
      }
      lines.push_back(word.substr(0, fit));
      const std::string rest = word.substr(fit);
      if (!rest.empty()) remaining = remaining.empty() ? rest : rest + " " + remaining;
    }
  }

  if (!currentLine.empty() && static_cast<int>(lines.size()) < maxLines) {
    lines.push_back(currentLine);
  }

  return lines;
}

// Note: Internal driver treats screen in command orientation; this library exposes a logical orientation
int GfxRenderer::getScreenWidth() const {
  switch (orientation) {
    case Portrait:
    case PortraitInverted:
      // 480px wide in portrait logical coordinates
      return panelHeight;
    case LandscapeClockwise:
    case LandscapeCounterClockwise:
      // 800px wide in landscape logical coordinates
      return panelWidth;
  }
  return panelHeight;
}

int GfxRenderer::getScreenHeight() const {
  switch (orientation) {
    case Portrait:
    case PortraitInverted:
      // 800px tall in portrait logical coordinates
      return panelWidth;
    case LandscapeClockwise:
    case LandscapeCounterClockwise:
      // 480px tall in landscape logical coordinates
      return panelHeight;
  }
  return panelWidth;
}

void GfxRenderer::tapToLogical(float nx, float ny, int& outX, int& outY) const {
  int phyX = static_cast<int>(nx * panelWidth);
  int phyY = static_cast<int>(ny * panelHeight);
  if (phyX < 0) phyX = 0;
  if (phyX > panelWidth - 1) phyX = panelWidth - 1;
  if (phyY < 0) phyY = 0;
  if (phyY > panelHeight - 1) phyY = panelHeight - 1;

  switch (orientation) {
    case Portrait:
      outX = panelHeight - 1 - phyY;
      outY = phyX;
      break;
    case PortraitInverted:
      outX = phyY;
      outY = panelWidth - 1 - phyX;
      break;
    case LandscapeClockwise:
      outX = panelWidth - 1 - phyX;
      outY = panelHeight - 1 - phyY;
      break;
    case LandscapeCounterClockwise:
    default:
      outX = phyX;
      outY = phyY;
      break;
  }
}

// Translate a logical rect through rotateCoordinates and take the bounding
// box of its four corners on the physical panel. Output coords are inclusive
// and clamped. Returns false if the rect ends up fully off-panel.
static bool logicalRectToPhysicalBounds(GfxRenderer::Orientation orientation, int lx, int ly, int lw, int lh,
                                        uint16_t panelWidth, uint16_t panelHeight, int* outX0, int* outY0, int* outX1,
                                        int* outY1) {
  if (lw <= 0 || lh <= 0) return false;
  int minX = INT32_MAX;
  int minY = INT32_MAX;
  int maxX = INT32_MIN;
  int maxY = INT32_MIN;
  const int corners[4][2] = {{lx, ly}, {lx + lw - 1, ly}, {lx, ly + lh - 1}, {lx + lw - 1, ly + lh - 1}};
  for (auto& c : corners) {
    int phyX;
    int phyY;
    rotateCoordinates(orientation, c[0], c[1], &phyX, &phyY, panelWidth, panelHeight);
    if (phyX < minX) minX = phyX;
    if (phyY < minY) minY = phyY;
    if (phyX > maxX) maxX = phyX;
    if (phyY > maxY) maxY = phyY;
  }
  if (minX < 0) minX = 0;
  if (minY < 0) minY = 0;
  if (maxX >= panelWidth) maxX = panelWidth - 1;
  if (maxY >= panelHeight) maxY = panelHeight - 1;
  if (minX > maxX || minY > maxY) return false;
  *outX0 = minX;
  *outY0 = minY;
  *outX1 = maxX;
  *outY1 = maxY;
  return true;
}

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
bool GfxRenderer::physicalBounds(XpUiRect logical, int& left, int& top, int& right, int& bottom) const {
  return logicalRectToPhysicalBounds(orientation, logical.x, logical.y, logical.w, logical.h, panelWidth, panelHeight,
                                     &left, &top, &right, &bottom);
}
#endif

size_t GfxRenderer::getRegionByteSize(int lx, int ly, int lw, int lh) const {
  int x0, y0, x1, y1;
  if (!logicalRectToPhysicalBounds(orientation, lx, ly, lw, lh, panelWidth, panelHeight, &x0, &y0, &x1, &y1)) {
    return 0;
  }
  // x bounds are in pixels; widen to byte boundaries on either side so per-row
  // memcpy stays byte-aligned even when the logical rect doesn't.
  const int byteX0 = x0 / 8;
  const int byteX1 = x1 / 8;
  const int bytesPerRow = byteX1 - byteX0 + 1;
  const int rowCount = y1 - y0 + 1;
  return static_cast<size_t>(bytesPerRow) * static_cast<size_t>(rowCount);
}

bool GfxRenderer::copyRegionToBuffer(int lx, int ly, int lw, int lh, uint8_t* buf, size_t bufSize) const {
  int x0, y0, x1, y1;
  if (!logicalRectToPhysicalBounds(orientation, lx, ly, lw, lh, panelWidth, panelHeight, &x0, &y0, &x1, &y1)) {
    return false;
  }
  const int byteX0 = x0 / 8;
  const int byteX1 = x1 / 8;
  const int bytesPerRow = byteX1 - byteX0 + 1;
  const int rowCount = y1 - y0 + 1;
  const size_t needed = static_cast<size_t>(bytesPerRow) * static_cast<size_t>(rowCount);
  if (bufSize < needed || !frameBuffer || !buf) return false;
  for (int row = 0; row < rowCount; row++) {
    const uint8_t* src = frameBuffer + (y0 + row) * panelWidthBytes + byteX0;
    memcpy(buf + row * bytesPerRow, src, bytesPerRow);
  }
  return true;
}

bool GfxRenderer::copyBufferToRegion(int lx, int ly, int lw, int lh, const uint8_t* buf, size_t bufSize) const {
  int x0, y0, x1, y1;
  if (!logicalRectToPhysicalBounds(orientation, lx, ly, lw, lh, panelWidth, panelHeight, &x0, &y0, &x1, &y1)) {
    return false;
  }
  const int byteX0 = x0 / 8;
  const int byteX1 = x1 / 8;
  const int bytesPerRow = byteX1 - byteX0 + 1;
  const int rowCount = y1 - y0 + 1;
  const size_t needed = static_cast<size_t>(bytesPerRow) * static_cast<size_t>(rowCount);
  if (bufSize < needed || !frameBuffer || !buf) return false;
  for (int row = 0; row < rowCount; row++) {
    uint8_t* dst = frameBuffer + (y0 + row) * panelWidthBytes + byteX0;
    memcpy(dst, buf + row * bytesPerRow, bytesPerRow);
  }
  return true;
}

int GfxRenderer::getSpaceWidth(const int fontId, const EpdFontFamily::Style style) const {
  const auto provider = textProvider();
  return xp_native_space(&provider, fontId, style);
}

int GfxRenderer::getSpaceAdvance(const int fontId, const uint32_t leftCp, const uint32_t rightCp,
                                 const EpdFontFamily::Style style) const {
  const auto provider = textProvider();
  return xp_native_gap(&provider, fontId, leftCp, rightCp, style);
}

int GfxRenderer::getKerning(const int fontId, const uint32_t leftCp, const uint32_t rightCp,
                            const EpdFontFamily::Style style, const int8_t tracking) const {
  const auto provider = textProvider();
  return xp_native_kern(&provider, fontId, leftCp, rightCp, style, tracking);
}

int GfxRenderer::getTextAdvanceX(const int fontId, const char* text, EpdFontFamily::Style style, const int8_t tracking,
                                 const BidiUtils::BidiBaseDir baseDir, const TextMeasureMode mode) const {
  const auto provider = textProvider();
  return xp_native_advance(&provider, fontId, reinterpret_cast<const uint8_t*>(text), text ? strlen(text) : 0, style,
                           tracking, static_cast<int32_t>(baseDir), mode == TextMeasureMode::Layout);
}

bool GfxRenderer::getCodepointMetrics(const int fontId, const uint32_t cp, const EpdFontFamily::Style style,
                                      int32_t& advanceFP, int& top) const {
  const auto provider = textProvider();
  int32_t measuredTop = 0;
  if (!xp_native_codepoint(&provider, fontId, cp, style, &advanceFP, &measuredTop)) return false;
  top = measuredTop;
  return true;
}

int GfxRenderer::drawScaledCodepoint(const int fontId, const uint32_t cp, const EpdFontFamily::Style style, const int x,
                                     const int baselineY, const int scale256) const {
  if (scale256 <= 0) return 0;
  if (fontCacheManager_ && fontCacheManager_->isScanning()) {
    char utf8[5] = {};
    utf8AppendCodepoint(utf8, cp);
    fontCacheManager_->recordText(utf8, fontId, style);
    return 0;
  }
  const auto* font = fontMap.font(fontId, style);
  if (!font) return 0;
  XpGlyphPaint paint{glyphTarget(), {}, x, baselineY, true};
  glyphSource(font->data, paint.source);
  GlyphContext context{
      {fontMap.raw(), reinterpret_cast<const void* const*>(&font->data)}, this, fontId, style, false, false, &paint};
  const auto provider = textProvider();
  return xp_native_draw_scaled_pixels(&provider, fontId, cp, style, scale256,
                                      reinterpret_cast<const void* const*>(&font->data), &context, &paint,
                                      &xp_font_glyph_miss);
}

int GfxRenderer::getFontAscenderSize(const int fontId) const {
  const auto* font = fontMap.data(fontId);
  if (!font) {
    LOG_ERR("GFX", "Font %d not found", fontId);
    return 0;
  }

  return font->ascender;
}

int GfxRenderer::getLineHeight(const int fontId) const {
  const auto* font = fontMap.data(fontId);
  if (!font) {
    LOG_ERR("GFX", "Font %d not found", fontId);
    return 0;
  }

  return font->advanceY;
}

int GfxRenderer::getLineHeight(const int fontId, const float compression) const {
  const auto points = xp_font_registry_query(fontMap.raw(), XP_FONT_POINTS, fontId, 0, nullptr).value;
  const float pixels = points ? static_cast<float>(points * FONT_RASTER_DPI) / 72.0f : getLineHeight(fontId);
  return static_cast<int>(pixels * compression + 0.5f);
}

int GfxRenderer::getTextHeight(const int fontId) const {
  const auto* font = fontMap.data(fontId);
  if (!font) {
    LOG_ERR("GFX", "Font %d not found", fontId);
    return 0;
  }
  return font->ascender;
}

void GfxRenderer::drawTextRotated90CW(const int fontId, const int x, const int y, const char* text, const bool black,
                                      const EpdFontFamily::Style style) const {
#if XP_UI_PREPARED_TEXT && (defined(XP_APP_TEST) || XP_FBF_COMPARE)
  if (preparedText) {
    preparedText->plain(fontId, x, y, text, black, style, true);
    return;
  }
#endif
  drawGlyphRun(fontId, x, y, text, black, style, BidiUtils::BidiBaseDir::LTR, 0, true);
}

uint8_t* GfxRenderer::getFrameBuffer() const { return frameBuffer; }

size_t GfxRenderer::getBufferSize() const {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  return display.getBufferSize();
#else
  return frameBufferSize;
#endif
}

// unused
// void GfxRenderer::grayscaleRevert() const { display.grayscaleRevert(); }

void GfxRenderer::displayGrayscaleBase(HalDisplay::RefreshMode fallback) const {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  publishPresentation(nullptr);
#endif
  absoluteGrayPlanes = false;
  display.displayGrayscaleBase(applyPromotedRefresh(fallback), fadingFix);
}

bool GfxRenderer::displayGrayscaleBase(HalDisplay::GrayscaleMode mode, HalDisplay::RefreshMode fallback) const {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  publishPresentation(nullptr);
#endif
  absoluteGrayPlanes = false;
  if (!display.displayGrayscaleBase(mode, promotedRefreshPending_ ? promotedRefresh_ : fallback, fadingFix))
    return false;
  promotedRefreshPending_ = false;
  absoluteGrayPlanes = mode != HalDisplay::GrayscaleMode::Overlay;
  return true;
}

bool GfxRenderer::displayRetainedGrayscaleOverlay(int x, int y, int width, int height, bool restore) const {
  if (x < 0 || y < 0 || width <= 0 || height <= 0 || x >= getScreenWidth() || y >= getScreenHeight() ||
      width > getScreenWidth() - x || height > getScreenHeight() - y)
    return false;
  int ax, ay, bx, by;
  rotateCoordinates(orientation, x, y, &ax, &ay, panelWidth, panelHeight);
  rotateCoordinates(orientation, x + width - 1, y + height - 1, &bx, &by, panelWidth, panelHeight);
  const int x0 = std::min(ax, bx), y0 = std::min(ay, by);
  return display.displayRetainedGrayscaleOverlay(x0, y0, std::abs(ax - bx) + 1, std::abs(ay - by) + 1, restore);
}

void GfxRenderer::preconditionGrayscale() const { display.preconditionGrayscale(); }

void GfxRenderer::preconditionGrayscale(int x, int y, int w, int h) const {
  if (w <= 0 || h <= 0) return;
  // Rotate the logical rect's opposite corners to physical panel coords; the
  // physical bbox stays axis-aligned for all four orientations.
  int ax, ay, bx, by;
  rotateCoordinates(orientation, x, y, &ax, &ay, panelWidth, panelHeight);
  rotateCoordinates(orientation, x + w - 1, y + h - 1, &bx, &by, panelWidth, panelHeight);
  int x0 = ax < bx ? ax : bx, x1 = ax > bx ? ax : bx;
  int y0 = ay < by ? ay : by, y1 = ay > by ? ay : by;
  if (x0 < 0) x0 = 0;
  if (y0 < 0) y0 = 0;
  if (x1 >= panelWidth) x1 = panelWidth - 1;
  if (y1 >= panelHeight) y1 = panelHeight - 1;
  if (x1 < x0 || y1 < y0) return;
  display.preconditionGrayscale(static_cast<uint16_t>(x0), static_cast<uint16_t>(y0),
                                static_cast<uint16_t>(x1 - x0 + 1), static_cast<uint16_t>(y1 - y0 + 1));
}

void GfxRenderer::copyGrayscaleLsbBuffers() const { display.copyGrayscaleLsbBuffers(frameBuffer); }

void GfxRenderer::copyGrayscaleMsbBuffers() const { display.copyGrayscaleMsbBuffers(frameBuffer); }

void GfxRenderer::displayGrayBuffer() const {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  publishPresentation(nullptr);
#endif
  display.displayGrayBuffer(fadingFix);
  absoluteGrayPlanes = false;
}

void GfxRenderer::setRenderMode(RenderMode mode) {
  if (mode == BW && absoluteGrayPlanes) {
    display.cleanupGrayscaleBuffers(nullptr);  // cancel an unfinished absolute pass
    absoluteGrayPlanes = false;
  }
  renderMode = mode;
}

void GfxRenderer::writeGrayscalePlaneStrip(bool lsbPlane, const uint8_t* scratch, int yStart, int numRows) const {
  // Guard the uint16_t casts below: a negative would wrap to a huge length.
  assert(yStart >= 0 && numRows > 0 && yStart <= static_cast<int>(panelHeight) - numRows);
  display.writeGrayscalePlaneStrip(lsbPlane, scratch, static_cast<uint16_t>(yStart), static_cast<uint16_t>(numRows));
}

#if !FREEINK_BAND_ONLY
void GfxRenderer::freeBwBufferChunks() {
  for (auto& bwBufferChunk : bwBufferChunks) {
    if (bwBufferChunk) {
      free(bwBufferChunk);
      bwBufferChunk = nullptr;
    }
  }
}

/**
 * This should be called before grayscale buffers are populated.
 * A `restoreBwBuffer` call should always follow the grayscale render if this method was called.
 * Uses chunked allocation to avoid needing 48KB of contiguous memory.
 * Returns true if buffer was stored successfully, false if allocation failed.
 */
bool GfxRenderer::storeBwBuffer() {
  // Allocate and copy each chunk
  for (size_t i = 0; i < bwBufferChunks.size(); i++) {
    // Check if any chunks are already allocated
    if (bwBufferChunks[i]) {
      LOG_ERR("GFX", "!! BW buffer chunk %zu already stored - this is likely a bug, freeing chunk", i);
      free(bwBufferChunks[i]);
      bwBufferChunks[i] = nullptr;
    }

    const size_t offset = i * BW_BUFFER_CHUNK_SIZE;
    const size_t chunkSize = std::min(BW_BUFFER_CHUNK_SIZE, getBufferSize() - offset);
    bwBufferChunks[i] = static_cast<uint8_t*>(malloc(chunkSize));

    if (!bwBufferChunks[i]) {
      LOG_ERR("GFX", "!! Failed to allocate BW buffer chunk %zu (%zu bytes)", i, chunkSize);
      // Free previously allocated chunks
      freeBwBufferChunks();
      return false;
    }

    memcpy(bwBufferChunks[i], frameBuffer + offset, chunkSize);
  }

  LOG_DBG("GFX", "Stored BW buffer in %zu chunks (%zu bytes each)", bwBufferChunks.size(), BW_BUFFER_CHUNK_SIZE);
  return true;
}

/**
 * This can only be called if `storeBwBuffer` was called prior to the grayscale render.
 * It should be called to restore the BW buffer state after grayscale rendering is complete.
 * Uses chunked restoration to match chunked storage.
 */
void GfxRenderer::restoreBwBuffer(const bool resyncPanelBaseline) {
  // Check if all chunks are allocated
  bool missingChunks = false;
  for (const auto& bwBufferChunk : bwBufferChunks) {
    if (!bwBufferChunk) {
      missingChunks = true;
      break;
    }
  }

  if (missingChunks) {
    freeBwBufferChunks();
    return;
  }

  for (size_t i = 0; i < bwBufferChunks.size(); i++) {
    const size_t offset = i * BW_BUFFER_CHUNK_SIZE;
    const size_t chunkSize = std::min(BW_BUFFER_CHUNK_SIZE, getBufferSize() - offset);
    memcpy(frameBuffer + offset, bwBufferChunks[i], chunkSize);
  }

  if (resyncPanelBaseline) {
    display.cleanupGrayscaleBuffers(frameBuffer);
  }

  freeBwBufferChunks();
  LOG_DBG("GFX", "Restored and freed BW buffer chunks");
}

#else
void GfxRenderer::freeBwBufferChunks() {}
bool GfxRenderer::storeBwBuffer() { return true; }
void GfxRenderer::restoreBwBuffer(bool resync) {
  if (resync) display.cleanupGrayscaleBuffers(nullptr);
}
#endif
/**
 * Cleanup grayscale buffers using the current frame buffer.
 * Use this when BW buffer was re-rendered instead of stored/restored.
 */
void GfxRenderer::cleanupGrayscaleWithFrameBuffer() const {
#if FREEINK_UC8253_RESIDENT_ONLY
  if (display.usesBandPath()) return display.cleanupGrayscaleBuffers(nullptr);
#endif
  if (frameBuffer) display.cleanupGrayscaleBuffers(frameBuffer);
}

void GfxRenderer::getOrientedViewableTRBL(int* outTop, int* outRight, int* outBottom, int* outLeft) const {
  // Board truth: the bezel insets live in the active profile (panel-native
  // portrait frame); this only rotates them into the current orientation.
  const BoardConfig::ViewableInsets& vi = BoardConfig::ACTIVE.viewableInsets;
  switch (orientation) {
    case Portrait:
      *outTop = vi.top;
      *outRight = vi.right;
      *outBottom = vi.bottom;
      *outLeft = vi.left;
      break;
    case LandscapeClockwise:
      *outTop = vi.left;
      *outRight = vi.top;
      *outBottom = vi.right;
      *outLeft = vi.bottom;
      break;
    case PortraitInverted:
      *outTop = vi.bottom;
      *outRight = vi.left;
      *outBottom = vi.top;
      *outLeft = vi.right;
      break;
    case LandscapeCounterClockwise:
      *outTop = vi.right;
      *outRight = vi.bottom;
      *outBottom = vi.left;
      *outLeft = vi.top;
      break;
  }
}

XpNativeProvider GfxRenderer::textProvider() const { return xp_font_registry_provider(fontMap.raw()); }

void GfxRenderer::pageTarget(XpPageTarget& out, bool includeScanning) const {
  pageTargetFacts(out);
  if (includeScanning && fontCacheManager_) out.glyphs.scanning = fontCacheManager_->isScanning();
}

void GfxRenderer::pageTargetFacts(XpPageTarget& out) const {
  out.glyphs = glyphTargetFacts();
  out.fonts = fontMap.raw();
  out.native = const_cast<GfxRenderer*>(this);
  out.inverted = display.isInverted();
}

#if defined(XP_APP_TEST) || !defined(XP_SD_FONT_CATALOG)
extern "C" uint8_t xp_native_sd_font_load(void* raw, int32_t font) {
  const auto& renderer = *static_cast<const GfxRenderer*>(raw);
  const auto& provider = renderer.fontVariantProvider_;
  return provider.load && provider.load(provider.ctx, font);
}
#endif
extern "C" void xp_native_font_diagnostic(void*, uint32_t event, uint32_t value) {
  switch (static_cast<XpNativeDiagnostic>(event)) {
    case XpNativeDiagnostic::MissingFont:
      LOG_ERR("GFX", "Font %d not found", static_cast<int32_t>(value));
      break;
    case XpNativeDiagnostic::MissingGlyph:
      LOG_ERR("GFX", "No glyph for codepoint %d", static_cast<int32_t>(value));
      break;
    case XpNativeDiagnostic::BidiLimit:
      LOG_DBG("BIDI", "applyBidiVisual: input exceeds BIDI_MAX_LINE (%d chars), returning unprocessed",
              static_cast<int>(value));
      break;
  }
}

#if defined(XP_STRIP_RENDER) && XP_STRIP_RENDER

void GfxRenderer::copyStatusToStrip(int top, const bool sourceInverted) const {
  if (!_stripActive || top >= getScreenHeight()) return;
  top = std::max(top, 0);
  int ax, ay, bx, by;
  rotateCoordinates(orientation, 0, top, &ax, &ay, panelWidth, panelHeight);
  rotateCoordinates(orientation, getScreenWidth() - 1, getScreenHeight() - 1, &bx, &by, panelWidth, panelHeight);
  const int left = std::min(ax, bx), right = std::max(ax, bx);
  const int first = std::max<int>(_stripY0, std::min(ay, by));
  const int last = std::min(_stripY0 + _stripRows - 1, std::max(ay, by));
  for (int row = first; row <= last; ++row) {
    auto* out = _stripBuf + (row - _stripY0) * panelWidthBytes;
    const auto* in = frameBuffer + row * panelWidthBytes;
    for (int col = left; col <= right; ++col) {
      const uint8_t mask = 0x80 >> (col & 7);
      const uint8_t value = sourceInverted ? ~in[col / 8] : in[col / 8];
      out[col / 8] &= value | ~mask;
    }
  }
}
#endif

#ifdef XP_APP_TEST
extern "C" int32_t xp_native_font_compat_prewarm(void* raw, int32_t font, uint8_t backend, const char* text,
                                                 uint8_t styles, uint8_t metadata, uint8_t kernLig,
                                                 uint8_t accumulate) {
  const auto& renderer = *static_cast<const GfxRenderer*>(raw);
#ifdef XP_APP_TEST
  if (backend == 0) {
    const auto& fonts = renderer.getSdCardFonts();
    const auto it = fonts.find(font);
    return it != fonts.end() ? it->second->prewarm(text, styles, metadata != 0, kernLig != 0, accumulate != 0) : 0;
  }
#endif
#if CROSSPOINT_VECTOR_FONTS
  const auto& fonts = renderer.getTtfFonts();
  const auto it = fonts.find(font);
  if (it != fonts.end() && it->second) {
    if (accumulate)
      it->second->addCoverage(text);
    else
      it->second->build(text);
  }
#endif
  return 0;
}
extern "C" void xp_native_font_compat_clear(void* raw, int32_t font, uint8_t backend, uint8_t resident) {
  const auto& renderer = *static_cast<const GfxRenderer*>(raw);
#ifdef XP_APP_TEST
  if (backend == 0) {
    const auto& fonts = renderer.getSdCardFonts();
    const auto it = fonts.find(font);
    if (it != fonts.end()) {
      if (resident)
        it->second->releaseResidentCaches();
      else
        it->second->clearCache();
    }
    return;
  }
#endif
#if CROSSPOINT_VECTOR_FONTS
  const auto& fonts = renderer.getTtfFonts();
  const auto it = fonts.find(font);
  if (it != fonts.end() && it->second) {
    if (resident)
      it->second->releaseResidentCaches();
    else
      it->second->clearCache();
  }
#endif
}
#endif
extern "C" void xp_native_font_cache_diagnostic(const void* font, uint32_t event, uint32_t a, uint32_t b, uint32_t c,
                                                uint32_t d) {
  switch (event) {
    case 1:
      LOG_ERR("FDC", "Decompression failed for group %u", a);
      break;
    case 2:
      LOG_ERR("FDC", "Glyph %u not found in any group", a);
      break;
    case 3:
      LOG_ERR("FDC", "Failed to allocate %u bytes for hot group %u", a, b);
      break;
    case 4:
      LOG_ERR("FDC", "Failed to allocate %u bytes for glyph scratch", a);
      break;
    case 5:
      LOG_ERR("FDC", "All %u page buffer slots full, cannot prewarm fontData=%p", a, const_cast<void*>(font));
      break;
    case 6:
      LOG_DBG("FDC", "Glyph cap (%u) reached during prewarm; excess glyphs will use hot-group fallback", a);
      break;
    case 7:
      LOG_DBG("FDC", "Group cap (128) reached during prewarm; some groups will use hot-group fallback");
      break;
    case 8:
      LOG_ERR("FDC", "Failed to allocate page buffer (%u bytes, %u glyphs)", a, b);
      break;
    case 9:
      LOG_ERR("FDC", "Failed to allocate temp buffer (%u bytes) for group %u", a, b);
      break;
    case 10:
      LOG_DBG("FDC", "Prewarm: %u glyphs in %u bytes from %u groups (%d missed)", a, b, c, static_cast<int>(d));
      break;
    case 11:
      LOG_DBG("FCM", "Scan codepoint cap (%u) reached; excess glyphs will load on demand", a);
      break;
    case 12:
      LOG_DBG("FCM", "prewarmCache(SD): %d glyph(s) not found (styleMask=0x%02X)", static_cast<int>(a), b);
      break;
    case 13:
      LOG_DBG("FCM", "prewarmCache: %d glyph(s) not cached for style %d", static_cast<int>(a), static_cast<int>(b));
      break;
    case 14:
      LOG_DBG("FCM", "UI pixel miss U+%04X font=%d style=%u", a, static_cast<int>(b), c);
      break;
  }
}

#ifdef XP_APP_TEST
#include <gfx_sd_oracle.inc>
#endif
