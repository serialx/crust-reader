#include "ListBandPresentation.h"

#if (FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3) || defined(XP_HOME_BAND_TEST)
#ifndef XP_HOME_BAND_TEST
#include <esp_memory_utils.h>

#include "ProgressWindow.h"
#include "UITheme.h"
#include "components/OptionPopup.h"
#endif
#include <FreeInkUIGfxRenderer.h>
#include <Logging.h>
#include <Memory.h>
#include <PreparedTextLines.h>
#include <xp_simple_screen.h>

#include "fontIds.h"
extern HalDisplay display;

#include <algorithm>
#include <cstdlib>
#include <new>
#include <utility>

namespace {
constexpr int bandRows = residentpanel::bandRows;

#ifndef XP_HOME_BAND_TEST
// Order-dependent digest of uploaded rows. Each step is a bijection of the running value, so a frame
// that differs in a single word always gives another result. Word steps cost a sixth of ROM crc32.
uint32_t digest(uint32_t h, const uint8_t* bytes, size_t length) {
  const auto step = [&](uint32_t word) { h = ((h << 5 | h >> 27) ^ word) * 0x9E3779B1u; };
  for (; length >= 4; length -= 4, bytes += 4) {
    uint32_t word;
    if (reinterpret_cast<uintptr_t>(bytes) & 3)
      memcpy(&word, bytes, 4);
    else
      memcpy(&word, __builtin_assume_aligned(bytes, 4), 4);
    step(word);
  }
  for (; length; --length) step(*bytes++);
  return h;
}
#endif
}  // namespace

ListBandPresentation::ListBandPresentation(GfxRenderer& renderer, const XpUiScene& scene, const bool invert)
    : renderer(renderer), scene(scene), invert(invert) {}

ListBandPresentation::~ListBandPresentation() {
  if (installed) display.setResidentTextSource(nullptr);
#ifndef XP_HOME_BAND_TEST
  if (releaseRaster) releaseRaster(rasterOwner);
#endif
}

#ifndef XP_HOME_BAND_TEST
bool ListBandPresentation::nativePage(std::span<const uint8_t> data, int font, int x, int y, XpUiRect clip) {
  return xp_ui_plan_page_source(recordingList(), data.data(), data.size(), font, x, y, clip,
                                {clip.x, clip.y, clip.x + clip.w, clip.y + clip.h}, target.orientation);
}

#endif
bool ListBandPresentation::qrModules(XpUiRect bounds, XpUiRect clip, const uint8_t* bits, size_t bytes,
                                     uint8_t modules) {
  if (!bits || !modules || bytes > UINT16_MAX || bytes < (size_t(modules) * modules + 7) / 8) return false;
  auto* plan = listPlan.get();
  const int size = modules * std::max(1, std::min(bounds.w, bounds.h) / modules);
  const XpUiRect rect{static_cast<int16_t>(bounds.x + (bounds.w - size) / 2),
                      static_cast<int16_t>(bounds.y + (bounds.h - size) / 2), static_cast<int16_t>(size),
                      static_cast<int16_t>(size)};
  const XpPlanImage image{bits, rect, modules, modules, 1, 0, XP_PLAN_PACKED_BITS};
  xp_ui_plan_image(plan, &image, {clip.x, clip.y, clip.x + clip.w, clip.y + clip.h}, target.orientation, false);
  return xp_ui_plan_ready(plan);
}
std::unique_ptr<char[]> UiPlanMetrics::fitTitle(const GfxRenderer& renderer, int font, const char* text, int width,
                                                uint8_t style) {
  if (!text || !*text || width <= 0 || !renderer.recordingPlan() || !renderer.isSdCardFont(font)) return {};
  struct Probe {
    XpNativeProvider provider;
    int font, limit;
    uint8_t style;
    size_t end = 0;
    bool first = true;
  } probe{renderer.textProvider(), font, width, style};
  const auto measure = [](void* raw, const char* line) {
    auto& p = *static_cast<Probe*>(raw);
    size_t end;
    const int result = xp_native_title_width(&p.provider, p.font, reinterpret_cast<const uint8_t*>(line), strlen(line),
                                             p.style, p.limit, &end);
    if (p.first) p.end = end;
    p.first = false;
    return result;
  };
  const size_t length = strlen(text);
  const size_t capacity = PreparedTextLines::capacity(length, 1);
  auto line = makeUniqueNoThrow<char[]>(capacity);
  size_t count = 0;
  if (!line || !PreparedTextLines::emit(text, width, 1, false, measure, &probe, line.get(), capacity, count)) return {};
  const size_t bytes = strlen(line.get());
  // The ellipsis can displace a glyph before the first one that overflows.
  if (bytes >= 3 && strcmp(line.get(), text) && probe.end > bytes - 3 && probe.end <= length) {
    const auto start = bytes - 3;
    char edge[9];
    size_t end = start;
    for (int i = 0; i < 2 && end < probe.end; ++i) {
      ++end;
      while (end < probe.end && (text[end] & 0xc0) == 0x80) ++end;
    }
    if (end - start < sizeof(edge)) {
      memcpy(edge, text + start, end - start);
      edge[end - start] = 0;
      xp_font_screen_page_pixels(renderer.getFontMap().raw(), font, edge, 1 << style);
    }
  }
  return line;
}

void ListBandPresentation::includeHeaderMetrics() {
  // The next popup move reconstructs the header below the dialog.
  pageFontPixels(UI_12_FONT_ID, "H", 1);
  // Status preview copies its live battery and clock alphabet before list binding.
  pageFontPixels(SMALL_FONT_ID, popupUnderlay == PopupUnderlay::StatusDigits ? "0123456789%: APM" : "0", 1);
}

bool ListBandPresentation::pageFontPixels(int font, const char* text, uint8_t styles) {
  return xp_font_screen_page_pixels(renderer.getFontMap().raw(), font, text, styles);
}

bool ListBandPresentation::stamp(Paint paint, void* owner, const XpUiCommand& command, XpUiRect clip, Release release) {
  const auto previous = renderer.getClipRect();
  renderer.setClipRect(clip.x, clip.y, clip.w, clip.h);
  paint(owner, &target, &command, clip);
  renderer.setClipRect(previous[0], previous[1], previous[2], previous[3]);
  if (release) release(owner);
  return xp_ui_plan_ready(listPlan.get());
}

XpUiRect ListBandPresentation::inside(XpUiRect clip, XpUiRect rect) {
  if (clip.w <= 0 || clip.h <= 0) return rect;
  const int left = std::max(clip.x, rect.x), top = std::max(clip.y, rect.y);
  const int right = std::min(clip.x + clip.w, rect.x + rect.w), bottom = std::min(clip.y + clip.h, rect.y + rect.h);
  if (rect.w <= 0 || rect.h <= 0 || right <= left || bottom <= top) return clip;
  return {static_cast<int16_t>(left), static_cast<int16_t>(top), static_cast<int16_t>(right - left),
          static_cast<int16_t>(bottom - top)};
}

int RowCuts::measure(GfxRenderer& renderer, RowCuts* cuts, uint32_t handle, const char* text, int font, uint8_t bold,
                     uint8_t lines, int16_t width) {
  if (lines != 2) cuts = nullptr;
  if (cuts) {
    if (const int height = cuts->height(handle, font, bold, width)) return height;
  }
  freeink::ui::GfxRendererTarget target(renderer);
  target.setFont(0, font);
  freeink::ui::TextStyle style;
  style.bold = bold;
  style.maxLines = lines;
  const int height = freeink::ui::measureWrappedText(target, text, style, width).height;
  if (cuts && height > 0 && height <= UINT8_MAX && cuts->count < std::size(cuts->rows) &&
      (!cuts->count || (cuts->font == font && cuts->style == bold))) {
    cuts->font = font;
    cuts->style = bold;
    auto& cut = cuts->rows[cuts->count++];
    cut = {handle, width, 0, 0, false, uint8_t(height)};
    cut.wrap(renderer, text, font, bold);
  }
  return height;
}

bool RowCuts::label(const XpUiCommand& c) {
  return c.kind == XP_UI_TEXT_HANDLE && c.max_lines == 2 && !c.align && c.style <= 1 && c.resource < 0x10000000u &&
         c.resource % 4 == 1;
}

RowCuts::Cut* RowCuts::find(uint32_t handle) {
  for (unsigned i = 0; i < count; ++i)
    if (rows[i].handle == handle) return &rows[i];
  return nullptr;
}

void RowCuts::read(const XpUiCommand* commands, unsigned length) {
  if (!length || commands[0].kind != XP_UI_CLEAR ||
      (commands[0].text_start | (uint32_t(commands[0].text_len) << 16)) != generation)
    return;
  XpUiRect clip{};
  for (unsigned i = 1; i < length && count < std::size(rows); ++i) {
    const auto& c = commands[i];
    if (c.kind == XP_UI_CLIP) clip = c.rect;
    if (c.kind == XP_UI_POP) clip = {};
    if (!label(c) || !c.text_start || !c.width) continue;
    if (count && (font != c.font || style != c.style)) continue;
    font = c.font;
    style = c.style;
    const bool hidden = c.radius && clip.w;
    if (hidden) {
      hiddenRect = c.rect;
      hiddenClip = clip;
    }
    rows[count++] = {c.resource, c.rect.w, c.text_start, c.text_len, hidden, c.width};
  }
}

void RowCuts::forget(uint32_t handle) {
  if (auto* cut = find(handle)) cut->handle = 0;
}

void RowCuts::Cut::wrap(GfxRenderer& renderer, const char* value, int font, uint8_t bold) {
  // Resolve both slices while the current row's metrics are still in the SD table.
  const auto face = static_cast<EpdFontFamily::Style>(bold);
  if (height != 2 * renderer.getLineHeight(font) || renderer.getTextWidth(font, value, face) <= width) return;
  auto wrapped = renderer.wrappedText(font, value, width, 2, face);
  if (wrapped.size() != 2 || wrapped[0].empty()) return;
  const std::string_view text(value);
  const auto split = wrapped[0].size();
  if (split >= text.size() || split >= ELLIPSIS || text.substr(0, split) != wrapped[0]) return;
  const auto rest = text.substr(split + (text[split] == ' '));
  std::string_view tail(wrapped[1]);
  const bool ellipsis = rest != tail;
  if (ellipsis) {
    if (tail.size() < 3 || tail.substr(tail.size() - 3) != "…") return;
    tail.remove_suffix(3);
  }
  if (tail.size() >= ELLIPSIS || rest.substr(0, tail.size()) != tail) return;
  first = uint16_t(split);
  second = uint16_t(tail.size() | (ellipsis ? ELLIPSIS : 0));
}

int RowCuts::height(uint32_t handle, int id, uint8_t bold, int16_t width) {
  auto* cut = find(handle);
  if (!cut) return 0;
  if (valid && font == id && style == bold && cut->width == width &&
      generation == fontTableGeneration.load(std::memory_order_acquire))
    return cut->height;
  cut->handle = 0;
  return 0;
}

bool RowCuts::paint(GfxRenderer& renderer, const XpUiCommand& c, XpUiRect clip, const char* value) {
  if (!valid || !label(c) || (count && (font != c.font || style != c.style))) return false;
  auto* cut = find(c.resource);
  const int line = renderer.getLineHeight(c.font);
  if (!cut || !cut->first || !height(c.resource, c.font, c.style, c.rect.w)) return false;
  auto run = c;
  run.max_lines = 0;
  run.rect.y += std::max(0, (c.rect.h - 2 * line) / 2);
  const std::string_view text(value);
  if (cut->first >= text.size()) return false;
  const size_t start = cut->first + (text[cut->first] == ' ');
  char part[224];
  const size_t second = cut->second & ~ELLIPSIS;
  if (cut->first >= sizeof(part) || second + 3 >= sizeof(part) || start + second > text.size()) return false;
  memcpy(part, value, cut->first);
  part[cut->first] = 0;
  renderer.drawUiText(run, clip, part);
  if (cut->hidden && !memcmp(&c.rect, &hiddenRect, sizeof(c.rect)) && !memcmp(&clip, &hiddenClip, sizeof(clip)))
    return true;
  memcpy(part, value + start, second);
  if (cut->second & ELLIPSIS)
    memcpy(part + second, "…", 4);
  else
    part[second] = 0;
  run.rect.y += line;
  const auto before = xp_ui_plan_text_cursor(renderer.currentPlan());
  renderer.drawUiText(run, clip, part);
  cut->hidden = before == xp_ui_plan_text_cursor(renderer.currentPlan());
  return true;
}

void RowCuts::save(XpUiCommand* commands, unsigned length) const {
  if (!valid || !count || !length || commands[0].kind != XP_UI_CLEAR) return;
  const auto current = fontTableGeneration.load(std::memory_order_acquire);
  // Clear owns the generation. Handles have no arena text or stroke, so they
  // carry the source cuts, measured height and clipped-line flag.
  commands[0].text_start = uint16_t(current);
  commands[0].text_len = uint16_t(current >> 16);
  for (unsigned i = 1; i < length; ++i) {
    auto& c = commands[i];
    if (!label(c) || c.font != font || c.style != style) continue;
    for (unsigned j = 0; j < count; ++j) {
      const auto& cut = rows[j];
      if (!cut.first || c.resource != cut.handle || c.rect.w != cut.width) continue;
      c.text_start = cut.first;
      c.text_len = cut.second;
      c.radius = cut.hidden;
      c.width = cut.height;
    }
  }
}

namespace {
bool paintChapter(GfxRenderer& renderer, XpChapterCuts& cuts, const XpUiCommand& c, XpUiRect clip, const char* value) {
  if (c.kind != XP_UI_TEXT_HANDLE || c.max_lines != 1 || c.align || c.style > 1 || c.rect.w <= 0 || !cuts.stride ||
      c.resource < cuts.first || (c.resource - cuts.first) % cuts.stride)
    return false;
  const auto slot = (c.resource - cuts.first) / cuts.stride;
  if (slot >= std::size(cuts.lengths)) return false;
  if (cuts.generation != fontTableGeneration.load(std::memory_order_acquire) || cuts.font != c.font ||
      cuts.style != c.style || cuts.width != c.rect.w) {
    std::fill_n(cuts.lengths, std::size(cuts.lengths), 0);
    cuts.generation = fontTableGeneration.load(std::memory_order_acquire);
    cuts.font = c.font;
    cuts.width = c.rect.w;
    cuts.style = c.style;
  }
  auto& n = cuts.lengths[slot];
  const std::string_view source(value);
  if (n && n < source.size()) {
    std::string line(value, n);
    line += "…";
    renderer.drawUiText(c, clip, line.c_str());
    return true;
  }
  auto line = renderer.truncatedText(c.font, value, c.rect.w, static_cast<EpdFontFamily::Style>(c.style));
  n = 0;
  if (line.size() > 3 && line.size() <= UINT16_MAX && line.compare(line.size() - 3, 3, "…") == 0 &&
      line.size() - 3 < source.size() && !memcmp(value, line.data(), line.size() - 3) && line != value)
    n = line.size() - 3;
  renderer.drawUiText(c, clip, line.c_str());
  return true;
}
}  // namespace

bool ListBandPresentation::text(const XpUiCommand& command, XpUiRect clip, const char* value) {
  if (!value) return false;
  if ((!chapterCuts || !paintChapter(renderer, *chapterCuts, command, clip, value)) &&
      (!rowCuts || !rowCuts->paint(renderer, command, clip, value)))
    renderer.drawUiText(command, clip, value);
  return xp_ui_plan_ready(listPlan.get());
}

struct ListBandPresentation::Frozen {
  XpGlyphTarget target{};
  std::unique_ptr<uint8_t[]> scratch;
  const DetachedRows* underlay = nullptr;
  OwnedPlan listPlan;
  std::unique_ptr<OwnedPlan[]> popupPlans;
  unsigned popupCount = 0;
  bool invert = false;
  uint16_t planBytes = 0;
  static const uint8_t* band(void* raw, int first, int rows) {
    auto& frame = *static_cast<Frozen*>(raw);
    auto t = frame.target;
    t.buffer = frame.scratch.get();
    t.bufferLen = rows * residentpanel::stride();
    t.originY = first;
    t.rows = rows;
    t.strip = 1;
    if (frame.underlay) {
      const auto* base = frame.underlay->band(first, rows);
      if (!base) return nullptr;
      memcpy(t.buffer, base, t.bufferLen);
    }
    if (!xp_ui_plan_replay(frame.listPlan.get(), &t)) return nullptr;
    for (unsigned i = 0; i < frame.popupCount; ++i)
      if (!xp_ui_plan_replay(frame.popupPlans[i].get(), &t)) return nullptr;
    if (frame.invert)
      for (size_t i = 0; i < t.bufferLen; ++i) t.buffer[i] = ~t.buffer[i];
    return t.buffer;
  }
};

bool ListBandPresentation::releaseDetachedRows(DetachedRows& out) {
  if (!complete || preview.capture || !listPlan || !scratch) return false;
  auto frozen = makeUniqueNoThrow<Frozen>();
  if (!frozen) return false;
#ifndef XP_HOME_BAND_TEST
  if (raster && !detachedUnderlay) return false;
  frozen->underlay = detachedUnderlay;
#endif
  frozen->popupCount = popupCount;
  frozen->planBytes = planBytes();
  frozen->listPlan = std::move(listPlan);
  frozen->popupPlans = std::move(popupPlans);
  frozen->target = target;
  frozen->target.buffer = nullptr;
  frozen->scratch = std::move(scratch);
  frozen->invert = invert;
  static constexpr DetachedRows::Operations ops{Frozen::band,
                                                [](void* p) { delete static_cast<Frozen*>(p); },
                                                nullptr,
                                                nullptr,
                                                [](void* p) { return static_cast<Frozen*>(p)->scratch.get(); },
#ifndef XP_HOME_BAND_TEST
                                                [](void* p) -> size_t { return static_cast<Frozen*>(p)->planBytes; }
#endif
  };
  static constexpr auto prepared = [] {
    auto value = ops;
    value.allBandsPrepared = true;
    return value;
  }();
  const bool guaranteed = !frozen->underlay || frozen->underlay->allBandsPrepared();
  out.adopt(frozen.release(), guaranteed ? prepared : ops);
  return true;
}

#ifndef XP_HOME_BAND_TEST
constexpr DetachedRows::Operations ListBandPresentation::WITHOUT_POPUPS{
    nullptr, [](void* p) { delete static_cast<ListBandPresentation*>(p); }};

bool ListBandPresentation::popup(void* owner, const PopupRequest& request) {
  auto& frame = *static_cast<ListBandPresentation*>(owner);
  return frame.original && frame.submitPopup(request);
}
#endif

[[gnu::always_inline]] inline void ListBandPresentation::lendRows(PresentationSource::Use use, void* context) {
  PresentationRows rows{this, [](void* owner, uint8_t* dst, int first, int count) {
                          auto& frame = *static_cast<ListBandPresentation*>(owner);
#ifndef XP_HOME_BAND_TEST
                          if (frame.popupsDeferred && !frame.restorePopups()) return false;
#endif
                          return frame.paintRows(dst, first, count);
                        }};
#ifndef XP_HOME_BAND_TEST
  rows.popup = popup;
#endif
  use(context, rows);
}

bool ListBandPresentation::deliver(std::unique_ptr<ListBandPresentation> frame, PresentationSource::Use use,
                                   void* context, DetachedRows* serial) {
#ifndef XP_HOME_BAND_TEST
  if (frame->original) {
    if (serial && serial->deferPopups && frame->outlivesRoute()) {
      serial->adopt(frame.release(), WITHOUT_POPUPS);
      return true;
    }
    // A popup request may replace the saved popup. Restore it only when rows are read.
    if (serial && !frame->restorePopups()) return false;
    frame->popupsDeferred = !serial;
  }
#endif
  if (serial) {
    if (!frame->releaseDetachedRows(*serial)) return false;
    return true;
  }
  frame->lendRows(use, context);
#ifndef XP_HOME_BAND_TEST
  if (frame->taken) (void)frame.release();
#endif
  return true;
}

bool ListBandPresentation::prepare(const XpUiPaint& bindings, Freeze capture, bool allowOutputInversion) {
  return capture && collect(bindings, allowOutputInversion) && freezeResources(capture, bindings.context);
}

bool ListBandPresentation::collect(const XpUiPaint& bindings, bool allowOutputInversion) {
  wireInverted = display.isInverted();
  if (!scene.commands || !display.usesBandPath() || (wireInverted && !allowOutputInversion) || scene.command_count == 0)
    return false;
#ifndef XP_HOME_BAND_TEST
  if (!raster && scene.commands[0].kind != XP_UI_CLEAR) return false;
#else
  if (scene.commands[0].kind != XP_UI_CLEAR) return false;
#endif
  XpPageTarget page{};
  renderer.pageTarget(page);
  target = page.glyphs;
  if (target.width != residentpanel::width() || target.height != residentpanel::height() ||
      target.stride != residentpanel::stride() || target.strip || target.scanning || target.plane != GfxRenderer::BW)
    return false;
  if (!scratch) scratch = makeUniqueNoThrow<uint8_t[]>(residentpanel::bandBytes());
  resources = bindings;
  complete = scratch != nullptr;
  return complete;
}

const XpUiCommand* ListBandPresentation::collectedResource(uint32_t handle) const {
  if (complete) {
    for (unsigned i = 0; i < scene.command_count; ++i) {
      const auto& c = scene.commands[i];
      if ((c.kind == XP_UI_PAGE || c.kind == XP_UI_BITMAP || c.kind == XP_UI_TEXT_HANDLE) && c.resource == handle)
        return &c;
    }
  }
  return nullptr;
}

bool ListBandPresentation::recordList(Freeze freeze, void* owner) {
  const auto used = planBytes();
  if (!freeze || used >= 24 * 1024) return false;
  const auto* fonts = renderer.getFontMap().raw();
  // Owners with layout dependencies may already hold this capture.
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
      &preview};
  for (unsigned pass = 0; pass < 2; ++pass) {
    listPlan.reset(xp_ui_plan_create(target.width, target.height, 24 * 1024 - used));
    if (!listPlan || !(pass ? xp_font_screen_pin_resident(fonts) : xp_font_screen_scan_pixels(fonts))) return false;
    fontGeneration = fontTableGeneration.load(std::memory_order_acquire);
    bool ready;
    bool truncated = false;
    {
      GfxRenderer::RecordScope scope(renderer, *listPlan);
      ready = xp_ui_plan_scene(listPlan.get(), &scene, target.orientation, target.clip, &bindings,
                               scene.commands[0].kind == XP_UI_CLEAR ? &truncated : nullptr);
    }
    if (!pass) {
      const bool stable = fontTableGeneration.load(std::memory_order_acquire) == fontGeneration;
      const auto admission =
          xp_font_screen_load_pixels(fonts, XP_PIXELS_KERNING, ready && stable ? listPlan.get() : nullptr);
      if (admission == XP_FONT_SCREEN_BOUND || admission == XP_FONT_SCREEN_DEGRADED) {
        if (admission == XP_FONT_SCREEN_DEGRADED && rowCuts) rowCuts->invalidate();
        if (admission == XP_FONT_SCREEN_DEGRADED && homeTitle) *homeTitle = {};
        if (chapterCuts) {
          chapterCuts->generation =
              admission == XP_FONT_SCREEN_DEGRADED ? 0 : fontTableGeneration.load(std::memory_order_acquire);
          chapterCuts = nullptr;
        }
        if (admission == XP_FONT_SCREEN_DEGRADED)
          LOG_ERR("FBF", "List used built-in glyphs for unavailable SD characters");
        fontGeneration = fontTableGeneration.load(std::memory_order_acquire);
      }
      if (admission == XP_FONT_SCREEN_FAILED) return false;
      // Only an independent reader face (such as the text preview) needs another capture.
      if (admission == XP_FONT_SCREEN_RELOADED) {
        preview = {};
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
    return paintRows(strip(), residentpanel::first(), residentpanel::firstRows());
  }
  return false;
}
bool ListBandPresentation::freezeResources(Freeze capture, void* owner) {
  sampledHeader.reset();
#ifndef XP_HOME_BAND_TEST
  checkedPopups = UINT_MAX;
#endif
  if (complete && recordList(capture, owner)) {
    resources = {};
    return true;
  }
  LOG_ERR("FBF", "Cannot record list");
  complete = false;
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
#ifndef XP_HOME_BAND_TEST
  if (raster && !raster(rasterOwner, t)) return false;
  if (!listPlan && !raster) return false;
#endif
  if (listPlan && !xp_ui_plan_replay(listPlan.get(), &t)) return false;
  for (unsigned i = 0; i < popupCount; ++i)
    if (!xp_ui_plan_replay(popupPlans[i].get(), &t)) return false;
  if (invert) {
    for (int i = 0; i < residentpanel::stride() * rows; ++i) dest[i] = ~dest[i];
  }
  return true;
}

uint32_t ListBandPresentation::feed(void* ctx, uint8_t* dest, uint16_t first, uint16_t rows) {
  auto& self = *static_cast<ListBandPresentation*>(ctx);
  const bool firstBand = self.calls == 0;
#ifndef XP_HOME_BAND_TEST
  if (firstBand && self.preview.capture && self.recording)
    self.recording->operationDigest = self.operationSignature(self.recording->pixelDigest);
#endif
  // Replay the validated first band when it contains a committed status layer.
  if (dest != self.strip() || !rows || rows > bandRows || first + rows > residentpanel::height() ||
      (firstBand && (first != residentpanel::first() || rows != residentpanel::firstRows())) ||
      ((!firstBand || self.preview.capture) && !self.paintRows(dest, first, rows))) {
#if FREEINK_BAND_ONLY && !defined(XP_HOME_BAND_TEST)
    // Let the X4 owner close the transaction and retry a failed window.
    if (display.supportsProgressWindow()) return XP_DISPLAY_INVALID;
#endif
    display.abandonResidentText();
    return XP_DISPLAY_INVALID;
  }
  if ((residentpanel::forward() ? first : residentpanel::height() - first - rows) == self.completedRows) {
#ifndef XP_HOME_BAND_TEST
    if (self.recording && !self.recording->operationDigest)
      self.recording->pixelDigest = digest(self.recording->pixelDigest, dest, rows * residentpanel::stride());
#endif
    self.completedRows += rows;
  }
  if (self.wireInverted) {
    for (int i = 0; i < rows * residentpanel::stride(); ++i) dest[i] = ~dest[i];
  }
  ++self.calls;
  return 0;
}

#ifndef XP_HOME_BAND_TEST
bool ListBandPresentation::prepareOverlay(Raster underlay, void* page, XpUiPaint bindings, Release release) {
  raster = underlay;
  rasterOwner = page;
  releaseRaster = release;
  if (!collect(bindings, true)) return false;
  auto stampResource = [](void* ctx, ListBandPresentation& frame, const XpUiCommand& command, XpUiRect clip) {
    const auto& bindings = *static_cast<const XpUiPaint*>(ctx);
    return frame.stamp(bindings.resource, bindings.context, command, clip);
  };
  UiPlanMetrics metrics(renderer.getFontMap().raw());
  metrics.measureSpace(UI_12_FONT_ID);
  return freezeResources(stampResource, &bindings);
}

bool ListBandPresentation::prepareRaster(Raster paint, void* owner, Release release, uint8_t* sharedStrip) {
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
  borrowedStrip = sharedStrip;
  if (!borrowedStrip) scratch = makeUniqueNoThrow<uint8_t[]>(residentpanel::bandBytes());
  return complete = strip() != nullptr;
}

bool ListBandPresentation::prepareWhite() {
  return prepareRaster(
      [](void*, const XpGlyphTarget& band) {
        memset(band.buffer, 255, band.bufferLen);
        return true;
      },
      nullptr, nullptr);
}

#if !FREEINK_BAND_ONLY
bool ListBandPresentation::showWhitePopup(GfxRenderer& renderer, const PopupRequest& request) {
  auto frame = makeUniqueNoThrow<ListBandPresentation>(renderer, XpUiScene{});
  if (!frame || !frame->prepareWhite()) return false;
  Receipt white{};
  frame->replay(white, false);
  return frame->submitPopup(request);
}
#endif

#endif
namespace {
// The heap header and the nontrivial array destructor count precede the elements.
constexpr size_t planArrayOverhead = 8 + sizeof(size_t);
}  // namespace

size_t ListBandPresentation::planBytes() const {
  size_t bytes = underlayPlanBytes;
  if (listPlan) bytes += xp_ui_plan_bytes(listPlan.get());
  if (popupPlans) bytes += sizeof(OwnedPlan) * planCapacity + planArrayOverhead;
  for (unsigned i = 0; i < planCapacity; ++i)
    if (popupPlans[i]) bytes += xp_ui_plan_bytes(popupPlans[i].get());
  return bytes;
}

#ifndef XP_HOME_BAND_TEST
bool ListBandPresentation::reservePopupPlans(unsigned length) {
  if (planCapacity >= length) return true;
  if (length > UINT8_MAX) return false;
  const size_t used = planBytes();
  if (used + planArrayOverhead > 24 * 1024 || length > (24 * 1024 - used - planArrayOverhead) / sizeof(OwnedPlan))
    return false;
  auto plans = makeUniqueNoThrow<OwnedPlan[]>(length);
  if (!plans) return false;
  for (unsigned i = 0; i < planCapacity; ++i) plans[i] = std::move(popupPlans[i]);
  popupPlans = std::move(plans);
  planCapacity = length;
  return true;
}

namespace {
struct RustRecording {  // Recording in app/scene/overlay.rs
  const ListBandPresentation::Popup* entry;
  size_t budget;
  uint32_t* generation;
  ListBandPresentation::PopupUnderlay underlay;
  bool list;
};
static_assert(sizeof(void*) != 4 || (sizeof(RustRecording) == 16 && sizeof(ListBandPresentation::Popup) == 8));
extern "C" XpUiPlan* xp_popup_record(const RustRecording* request);
}  // namespace

bool ListBandPresentation::capturePopup(const Popup& popup, unsigned index) {
  // Adding an overlay preserves the verified prefix below it.
  if (checkedPopups > index) checkedPopups = UINT_MAX;
  if (!reservePopupPlans(index + 1)) return false;
  popupPlans[index].reset();
  const size_t used = planBytes();
  if (used >= 24 * 1024) return false;
  const size_t budget = 24 * 1024 - used;
  if (popup.kind != Popup::Kind::ReaderDialog) {
    const RustRecording request{&popup, budget, &fontGeneration, popupUnderlay, listPlan != nullptr};
    popupPlans[index].reset(xp_popup_record(&request));
    return popupPlans[index] != nullptr;
  }
  const auto* fonts = renderer.getFontMap().raw();
  auto paint = [&](XpUiPlan& plan) {
    GfxRenderer::RecordScope record(renderer, plan);
    popup.options->paintFrozenDialog(renderer, popup.value);
  };
  OwnedPlan plan(xp_ui_plan_create(residentpanel::width(), residentpanel::height(), budget));
  // A custom UI face can need new glyphs even when the popup uses its primary font.
  if (renderer.isSdCardFont(UI_12_FONT_ID)) {
    UiPlanMetrics metrics(fonts);
    if (!plan || !metrics.active()) return false;
    if (listPlan) includeHeaderMetrics();
    const auto scanned = fontTableGeneration.load(std::memory_order_acquire);
    paint(*plan);
    const bool stable = scanned == fontGeneration && scanned == fontTableGeneration.load(std::memory_order_acquire);
    const auto mode = popupUnderlay == PopupUnderlay::Bookmarks ? XP_PIXELS_OVER_LIST : XP_PIXELS_KERNING;
    const auto admission = xp_font_screen_load_pixels(fonts, mode, stable ? plan.get() : nullptr);
    if (admission != XP_FONT_SCREEN_BOUND && admission != XP_FONT_SCREEN_DEGRADED) return false;
    if (admission == XP_FONT_SCREEN_DEGRADED)
      LOG_ERR("FBF", "Popup used built-in glyphs for unavailable SD characters");
    fontGeneration = fontTableGeneration.load(std::memory_order_acquire);
    if (!xp_ui_plan_ready(plan.get())) return false;
    popupPlans[index] = std::move(plan);
    return true;
  }
  if (!plan || !xp_font_screen_pin_resident(fonts)) return false;
  const auto generation = fontTableGeneration.load(std::memory_order_acquire);
  paint(*plan);
  if (!xp_font_screen_end(fonts) || generation != fontTableGeneration.load(std::memory_order_acquire) ||
      !xp_ui_plan_ready(plan.get()))
    return false;
  popupPlans[index] = std::move(plan);
  return true;
}

void ListBandPresentation::useDetachedUnderlay(const DetachedRows& page) {
  accountUnderlay(page.planBytes());
  detachedUnderlay = &page;
  rasterOwner = const_cast<DetachedRows*>(&page);
  raster = [](void* owner, const XpGlyphTarget& band) {
    const auto* rows = static_cast<const DetachedRows*>(owner)->band(band.originY, band.rows);
    if (!rows) return false;
    memcpy(band.buffer, rows, band.bufferLen);
    return true;
  };
}

bool ListBandPresentation::prepareOption(const Popup& popup) {
  if (!capturePopup(popup, 0)) return false;
  popupCount = 1;
  return true;
}

bool ListBandPresentation::prepareSavedReaderDialog(const SavedOptionDialog& popup, int selection) {
  Popup dialog{};
  dialog.kind = Popup::Kind::SavedReaderDialog;
  dialog.saved = &popup;
  dialog.value = selection;
  return prepareOption(dialog);
}

bool ListBandPresentation::deferBaseline(HalDisplay::DeferredBaseline* baseline) {
  if (!installed || !display.deferResidentBaseline(baseline)) return false;
  installed = false;
  return true;
}

bool ListBandPresentation::prepareReaderDialog(const OptionPopup& popup) {
  Popup dialog{};
  dialog.kind = Popup::Kind::ReaderDialog;
  dialog.options = &popup;
  dialog.value = popup.currentSelection();
  if (!capturePopup(dialog, 0)) return false;
  popupCount = 1;
  return paintRows(scratch.get(), residentpanel::first(), residentpanel::firstRows());
}

bool ListBandPresentation::presentMessage(const char* message) {
  Popup popup{};
  popup.kind = Popup::Kind::Message;
  popup.message = message;
  if (!prepareOption(popup)) return false;
  const int first = residentpanel::first();
  // Sleep artwork replaces this popup or composites over the frame that preceded it.
  const bool ready = preparedBand(first, residentpanel::firstRows()) && install();
  if (ready) {
    renderer.displayBuffer(HalDisplay::FAST_REFRESH);
    LOG_INF("FBF", "Sleep entry popup bands=%u", calls);
  }
  return ready;
}

#if FREEINK_BAND_ONLY
uint32_t ListBandPresentation::previousProgress(const GfxRenderer& renderer, const Receipt& receipt) {
  if (!display.supportsProgressWindow()) return 0;
  return ProgressWindow::previous(renderer.displayedSource(), receipt);
}

bool ListBandPresentation::progressWindow(XpUiRect region, uint32_t previous) {
  if (!recording || !display.supportsProgressWindow() || popupCount) return false;
  const auto window = renderer.alignedWindow(region.x, region.y, region.w, region.h);
  const auto signature = ProgressWindow::outside(window, residentpanel::stride(), residentpanel::height(), bandRows,
                                                 [this](int first, int rows) { return preparedBand(first, rows); });
  recording->popupOrOutsideDigest = signature;
  if (!signature && !preparedBand(residentpanel::first(), residentpanel::firstRows())) display.abandonResidentText();
  return signature && previous == signature;
}
#endif

bool ListBandPresentation::restorePopups() {
  popupsDeferred = false;
  if (!original) return false;
  while (popupCount < 2 && original->popups[popupCount].kind != Popup::Kind::Empty) {
    if (!capturePopup(original->popups[popupCount], popupCount)) return false;
    ++popupCount;
  }
  return !publishPopup || popupCount == 0 || checkPixels(original->popupOrOutsideDigest);
}

bool ListBandPresentation::submitPopup(const PopupRequest& request) {
  unsigned index = popupCount;
  if (popupsDeferred) {
    while (index < 2 && original->popups[index].kind != Popup::Kind::Empty) ++index;
  }
  const unsigned previousCount = index;
  Popup next{};
  if (request.options) {
    if (index && original->popups[index - 1].kind == Popup::Kind::Options &&
        original->popups[index - 1].options == request.options)
      --index;
    next.kind = Popup::Kind::Options;
    next.options = request.options;
    next.value = static_cast<int16_t>(request.progress);
  } else if (request.message) {
    next.kind = Popup::Kind::Message;
    next.message = request.message;
  } else {
    if (!index || request.progress <= INT16_MIN || request.progress > INT16_MAX) return false;
    next = original->popups[--index];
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
    // Replacing the only popup leaves the verified list frame below. Otherwise check the restored stack.
    if (index == 0) {
      popupsDeferred = false;
    } else if (!restorePopups()) {
      return false;
    }
  }
  if (!capturePopup(next, index)) return false;
  popupCount = index + 1;
  if (!paintRows(scratch.get(), residentpanel::first(), residentpanel::firstRows())) return false;
  Receipt commit{};
  record(commit);
  if (!install() || (original->listWindows && !listWindow(WindowScreen::Popup))) return false;
  if (index == previousCount) homeSource.window.previous = 0;
  if (request.options) request.options->publishGeometry();
  request.refresh(renderer);
  if (completedRows == residentpanel::height() && complete && (request.options || esp_ptr_in_drom(next.message))) {
    original->popups[index] = next;
    original->popupOrOutsideDigest = commit.pixelDigest;
    if (publishPopup) renderer.publishPresentation(&original->source);
  }
  LOG_INF("FBF", "%s popup bands=%u", request.options ? "Option" : "Action", calls);
  return true;
}

PresentationSource* ListBandPresentation::publishRecord() {
  if (!recording || completedRows != residentpanel::height() || !complete) return nullptr;
  renderer.publishPresentation(&recording->source);
  return &recording->source;
}

bool ListBandPresentation::reproducesOriginal() {
  if (!original) return false;
  return !preview.capture && checkPixels(original->pixelDigest);
}

bool ListBandPresentation::operationSignature(uint32_t& value) const {
  if (BoardConfig::usesUc8279dBandPath() || !listPlan || raster) return false;
  // A verified list remains frozen while the popup is recorded.
  if (popupCount && checkedPopups == 0 && original && original->operationDigest)
    value = original->pixelDigest;
  else
    value = xp_ui_plan_signature(listPlan.get(), 2166136261u ^ static_cast<uint32_t>(invert));
  for (unsigned i = 0; i < popupCount; ++i) {
    if (!popupPlans[i]) return false;
    value = xp_ui_plan_signature(popupPlans[i].get(), value);
  }
  return true;
}

bool ListBandPresentation::checkPixels(uint32_t expected) {
  uint32_t value = 0;
  if (operationSignature(value)) {
    if (value != expected) return false;
    checkedPopups = popupCount;
    return true;
  }
  for (int y = residentpanel::first(); y >= 0 && y < residentpanel::height();
       y += residentpanel::forward() ? bandRows : -bandRows) {
    const int rows = std::min(bandRows, residentpanel::height() - y);
    if (!paintRows(scratch.get(), y, rows)) return false;
    value = digest(value, scratch.get(), rows * residentpanel::stride());
  }
  if (value != expected) return false;
  checkedPopups = popupCount;
  return true;
}
#endif

bool ListBandPresentation::install(bool replacePendingBaseline) {
  if (!complete || display.isInverted() != wireInverted ||
      fontTableGeneration.load(std::memory_order_acquire) != fontGeneration)
    return false;
  auto& source = homeSource.source;
  source = {sizeof(source),
            this,
            strip(),
            static_cast<uint32_t>(residentpanel::bandBytes()),
            bandRows,
            static_cast<uint16_t>(residentpanel::width()),
            feed};
  installed = display.setResidentTextSource(&source, replacePendingBaseline);
  if (!installed) return false;
  if (fontTableGeneration.load(std::memory_order_acquire) != fontGeneration) {
    display.setResidentTextSource(nullptr);
    installed = false;
    return false;
  }
#ifndef XP_HOME_BAND_TEST
  if (recording) {
    if (sampledHeader) recording->status = *sampledHeader;
    // Rust binds the sampled digits after install and before refresh.
    if (!preview.capture) recording->operationDigest = operationSignature(recording->pixelDigest);
  }
#endif
  return true;
}
#endif

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3 && !defined(XP_HOME_BAND_TEST)
// Each step has its own stack frame, so a deep one does not charge the others.
bool ListBandPresentation::take(PresentationRows& rows) {
  // No other source lends this callback, so the owner is a list frame.
  if (rows.popup != popup) return false;
  auto& frame = *static_cast<ListBandPresentation*>(rows.owner);
  return frame.taken = frame.outlivesRoute();
}

[[gnu::noinline]] bool ListBandPresentation::sendPopup(ListBandPresentation* taken, const PopupRequest& request) {
  std::unique_ptr<ListBandPresentation> frame(taken);
  return frame->submitPopup(request);
}

[[gnu::noinline]] bool ListBandPresentation::lend(ListBandPresentation* taken, PresentationSource::Use use,
                                                  void* context) {
  std::unique_ptr<ListBandPresentation> frame(taken);
  if (!frame->restorePopups()) return false;
  frame->lendRows(use, context);
  return true;
}

[[gnu::noinline]] bool ListBandPresentation::finish(DetachedRows& rows) {
  void* owner;
  const DetachedRows::Operations* operations;
  rows.take(owner, operations);
  if (operations != &WITHOUT_POPUPS) {
    if (operations) rows.adopt(owner, *operations);
    return operations;
  }
  std::unique_ptr<ListBandPresentation> frame(static_cast<ListBandPresentation*>(owner));
  return frame->restorePopups() && frame->releaseDetachedRows(rows);
}

// `object` is the lent rows, a taken frame or the detached rows. Popup and Lend always drop the frame.
extern "C" bool xp_native_list_frame(XpListFrame step, void* object, PresentationSource::Use use, void* context) {
  switch (step) {
    case XpListFrame::Take:
      return ListBandPresentation::take(*static_cast<PresentationRows*>(object));
    case XpListFrame::Popup:
      return ListBandPresentation::sendPopup(static_cast<ListBandPresentation*>(object),
                                             *static_cast<const PopupRequest*>(context));
    case XpListFrame::Lend:
      return ListBandPresentation::lend(static_cast<ListBandPresentation*>(object), use, context);
    case XpListFrame::Finish:
      return ListBandPresentation::finish(*static_cast<DetachedRows*>(object));
  }
  return false;
}
#endif
