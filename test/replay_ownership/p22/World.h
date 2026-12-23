#pragma once

// One scripted world under the shipping dictionary publication and under its Rust owner. It
// also serves the headers the shipping files include. Every physical call is traced, so two
// runs with equal traces did the same work in the same order.
#include <BoardConfig.h>
#include <Memory.h>
#include <PresentationSource.h>
#include <xp_app.h>
#include <xp_display.h>
#include <xp_page_paint.h>
#include <xp_ui.h>

#include <algorithm>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <iterator>
#include <memory>
#include <new>
#include <sstream>
#include <string>
#include <string_view>
#include <vector>

#define CHECK(expr)                                      \
  do {                                                   \
    if (!(expr)) {                                       \
      std::fprintf(stderr, "%d: %s\n", __LINE__, #expr); \
      std::abort();                                      \
    }                                                    \
  } while (false)

struct Rect {
  int x, y, width, height;
};
inline std::ostringstream trace;
inline uint32_t hash(uint32_t seed, uint32_t value) {
  value = (seed ^ value) * 2654435761u;
  return value ^ value >> 15;
}
inline uint32_t hash(uint32_t seed, const char* text) {
  if (!text) return hash(seed, 0x100);
  for (; *text; ++text) seed = hash(seed, uint8_t(*text));
  return seed;
}

// Which physical step fails. A count is the call number, from 1.
struct Script {
  uint32_t deny = 0;     // first refused allocation
  uint32_t denials = 1;  // refused allocations from there
  uint32_t capture = 0;  // the screen cannot describe itself
  uint32_t prepare = 0;  // page raster operands
  uint32_t band = 0;     // page rows
  uint32_t dialog = 0;   // recorded dialog, as after a changed font generation
  uint32_t action = 0;   // reader action message
  uint32_t install = 0;  // display source
  uint32_t wild = 0;     // the display asks for a band it must not get
  uint32_t strip = 0;    // the renderer already draws into a strip at this query
  uint32_t orientation = 0;
  uint32_t hints = 0;  // button remap
  bool inverted = false;
};
inline Script script;
struct Counts {
  uint32_t deny, capture, prepare, band, dialog, action, install, strip;
};
inline Counts counts;
inline bool fails(uint32_t& count, uint32_t at, uint32_t length = 1) {
  ++count;
  return at && count >= at && count < at + length;
}
// The screen turns only between the steps, but captured rows keep their own orientation.
inline uint32_t orientation;
inline void play(const Script& next) {
  script = next;
  counts = {};
  orientation = next.orientation;
}

bool displaying();
struct Display {
  XpDisplaySource* source = nullptr;
  bool isInverted() const { return script.inverted; }
  bool setResidentTextSource(XpDisplaySource* next, bool replace = false) {
    CHECK(!replace);
    if (next && fails(counts.install, script.install)) {
      trace << " no-install";
      return false;
    }
    trace << (next ? " install" : displaying() ? " detach" : " detach-unpublished");
    source = next;
    return true;
  }
  void abandonResidentText() { trace << " abandon"; }
};
inline Display display;

// The publication rules come from GfxRenderer.h.
class GfxRenderer {
  mutable const PresentationSource* lastSource = nullptr;
  mutable OwnedPresentation* navigationOrigin_ = nullptr;
  mutable PresentationSource directSource{};

 public:
  using Orientation = uint32_t;
#include "publication.inc"
  Orientation getOrientation() const { return orientation; }
  void setOrientation(Orientation next) const { orientation = next; }
  void pageTarget(XpPageTarget& out, bool scanning) const {
    CHECK(!scanning);
    trace << " target " << orientation;
    out = {};
    static uint8_t frame;
    out.glyphs = {&frame,
                  uint32_t(residentpanel::stride() * residentpanel::height()),
                  residentpanel::width(),
                  residentpanel::height(),
                  residentpanel::stride(),
                  0,
                  residentpanel::height(),
                  {3, 5, 700, 400},
                  uint8_t(orientation),
                  0,
                  1,
                  uint8_t(fails(counts.strip, script.strip)),
                  0};
  }
};
extern GfxRenderer renderer;

class SavedOptionDialog;
// The parts of the widget that the shipping copy and the submission read.
class OptionPopup {
 public:
  static constexpr int MAX_OPTIONS = 16;
  std::string title, headline, message;
  std::vector<std::string> options;
  int firstOption = 0, selected = 0;
  const char* name;
  explicit OptionPopup(const char* name) : name(name) {}

  bool wrapRows(DetachedRows& rows, int selection, bool repeat) const;
  void publishGeometry() const { trace << " geometry " << name; }
  size_t optionCount() const { return options.size(); }
  const char* caption() const { return title.empty() ? nullptr : title.c_str(); }
  const char* subject() const { return headline.empty() ? nullptr : headline.c_str(); }
  const char* body() const { return message.empty() ? nullptr : message.c_str(); }
  const char* optionLabel(unsigned i) const { return options[i].c_str(); }

  // Only the visible labels count, so a complete copy draws the same dialog.
  template <class Content>
  static uint32_t draw(const Content& content, int selection) {
    uint32_t seed = hash(content.optionCount(), content.firstOption);
    for (const char* text : {content.caption(), content.subject(), content.body()}) seed = hash(seed, text);
    const auto end = std::min<size_t>(content.optionCount(), content.firstOption + MAX_OPTIONS);
    for (size_t i = content.firstOption; i < end; ++i) seed = hash(seed, content.optionLabel(i));
    return hash(seed, selection);
  }
};

// The composed frame keeps its owner. This double keeps its calls, its order and its charge.
class ListBandPresentation {
 public:
  struct Popup {
    enum class Kind : uint8_t { Empty, Options, SavedOptions };
    const OptionPopup* options = nullptr;
    const SavedOptionDialog* saved = nullptr;
    int16_t value = INT16_MIN;
    Kind kind = Kind::Empty;
  };
  using Raster = bool (*)(void*, const XpGlyphTarget&);
  explicit ListBandPresentation(GfxRenderer&, const XpUiScene&) {}
  void accountUnderlay(size_t bytes) { underlay = bytes; }
  bool prepareRaster(Raster next, void* data, void (*release)(void*)) {
    CHECK(!release);
    XpPageTarget page{};
    renderer.pageTarget(page, false);
    target = page.glyphs;
    if (target.strip) return false;
    paint = next;
    owner = data;
    strip = makeUniqueNoThrow<uint8_t[]>(residentpanel::bandBytes());
    return strip != nullptr;
  }
  bool prepareWhite() { std::abort(); }  // The dictionary always has a page.
  bool prepareOption(const Popup& popup);
  size_t planBytes() const { return underlay + (plan ? 1000 : 0); }
  const uint8_t* preparedBand(int first, int count) {
    auto band = target;
    band.buffer = strip.get();
    band.strip = 1;
    band.originY = first;
    band.rows = count;
    band.bufferLen = count * band.stride;
    if (!paint(owner, band)) return nullptr;
    for (uint32_t i = 0, at = first * band.stride; i < band.bufferLen; ++i, ++at) band.buffer[i] ^= seed >> (at & 15);
    return band.buffer;
  }

 private:
  XpGlyphTarget target{};
  Raster paint = nullptr;
  void* owner = nullptr;
  size_t underlay = 0;
  uint32_t seed = 0;
  std::unique_ptr<uint8_t[]> strip, plan;
};

struct ReaderActionLabels {
  static constexpr uint8_t noProgress = UINT8_MAX;
  const char* messages[2]{};
  uint8_t progress[2]{noProgress, noProgress};
};
// Row 19 replaces this layer. The double nests the page like it and adds no pixels.
struct ReaderActionPresentation {
  using Remember = bool (*)(void*, const ReaderActionLabels&);
  static bool replay(GfxRenderer&, PresentationSource root, PresentationSource::Replay page, ReaderActionLabels labels,
                     Remember, PresentationSource::Use, void*, DetachedRows*, bool repeat);
};

#include "components/ResidentImageFrame.h"
