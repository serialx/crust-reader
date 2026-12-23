// The native owners and the Rust owners run the same scenarios. Each run prints
// an ordered trace, and check.py requires equal traces.
#include <Memory.h>
#include <PresentationSource.h>
#include <xp_ffi.h>

#include <array>
#include <cassert>
#include <cstdio>
#include <string>
#include <vector>

static bool rust;
static int deny, attempts, turned = 3;
extern "C" {
void note(const char* what, int value) { printf("%s %d\n", what, value); }
bool permit(const char* what) {
  const bool ok = ++attempts != deny;
  printf("allocate %s %d\n", what, ok);
  return ok;
}
int orientation() { return turned; }
void set_orientation(int value) { note("orientation", turned = value); }
void refresh_panel(uint8_t mode) { note("refresh", mode); }
}
struct Rect {
  int x = 0, y = 0, w = 0, h = 0;
};
class GfxRenderer {
 public:
  using Orientation = int;
  int getOrientation() const { return orientation(); }
  void setOrientation(int value) { set_orientation(value); }
} renderer;
struct XpUiScene {};

template <class T>
const char* label();
template <class T, class... Args>
std::unique_ptr<T> allocate(Args&&... args) {
  if (!strcmp(label<T>(), "dialog")) note("dialog bytes", sizeof(T));
  if (!permit(label<T>())) return {};
  return std::unique_ptr<T>(new T(std::forward<Args>(args)...));
}
template <class T>
std::unique_ptr<T> allocate(size_t n)
  requires std::is_unbounded_array_v<T>
{
  if (!permit("labels")) return {};
  return makeUniqueNoThrow<T>(n);
}

class OptionPopup {
 public:
  static constexpr int MAX_OPTIONS = 16;
  std::string title = "Error", headline, message;
  std::vector<std::string> ownedStrings{"Back"};
  int firstOption = 0, selected = 0;
#include "widget.inc"
  bool wrapRows(DetachedRows& rows, int selection, bool repeat) const;
};
struct ReaderOptionAccess;
#include "saved.inc"
struct ReaderOptionAccess {
  static std::string text(const SavedOptionDialog& s) {
    return std::string(s.caption()) + "|" + s.optionLabel(s.firstOption) + "|" + std::to_string(s.optionCount());
  }
};
static_assert(alignof(SavedOptionDialog) == alignof(void*));
extern "C" bool describe(const OptionPopup* live, const SavedOptionDialog* saved, int selection, char* out,
                         size_t size) {
  assert(!live != !saved);
  const auto text = live ? live->title + "|" + live->ownedStrings[0] + "|" + std::to_string(live->optionCount())
                         : ReaderOptionAccess::text(*saved);
  snprintf(out, size, "%s|%d|%d", text.c_str(), selection, turned);
  printf("record %s %s\n", live ? "live" : "saved", out);
  return true;
}
extern "C" SavedOptionDialog* save_labels(const OptionPopup* live) {
  return SavedOptionDialog::capture(*live).release();
}
extern "C" void release_labels(SavedOptionDialog* p) {
  note("drop labels", 0);
  delete p;
}
extern "C" int selected(const OptionPopup* p) { return p->selected; }

// The allocation, budget and paint order of ListBandPresentation.cpp.
struct ListBandPresentation {
  struct Popup {
    enum class Kind { Options, SavedOptions } kind;
    int value;
    const OptionPopup* options;
    const SavedOptionDialog* saved;
  };
  using Raster = bool (*)(void*, const XpGlyphTarget&);
  Raster raster{};
  void* owner{};
  size_t used = 0;
  bool plan = false;
  std::array<char, 64> text{};
  std::vector<uint8_t> strip;
  ListBandPresentation(GfxRenderer&, XpUiScene) {}
  ~ListBandPresentation() { note("drop frame", 0); }
  void accountUnderlay(size_t bytes) { note("charge", used = std::min<size_t>(bytes, 24 * 1024)); }
  bool prepareRaster(Raster paint, void* p, void*) {
    raster = paint;
    owner = p;
    if (!permit("strip")) return false;
    strip.resize(80 * residentpanel::stride());
    return true;
  }
  bool prepareWhite() {
    return prepareRaster(
        [](void*, const XpGlyphTarget& t) {
          memset(t.buffer, 255, t.bufferLen);
          return true;
        },
        nullptr, nullptr);
  }
  bool prepareOption(const Popup& p) {
    if (used >= 24 * 1024 || !permit("plan")) return false;
    plan = true;
    assert((p.kind == Popup::Kind::Options) == (p.options != nullptr));
    return describe(p.options, p.saved, p.value, text.data(), text.size());
  }
  const uint8_t* preparedBand(int first, int count) {
    XpGlyphTarget t{};
    t.buffer = strip.data();
    t.bufferLen = count * residentpanel::stride();
    t.originY = first;
    t.rows = count;
    if (!raster(owner, t)) return nullptr;
    for (size_t i = 0; i < text.size(); ++i) strip[i] ^= text[i];
    return strip.data();
  }
  size_t planBytes() const { return used + (plan ? 700 : 0); }
};
#include "dialog.inc"
template <>
const char* label<DialogRows>() {
  return "dialog";
}
template <>
const char* label<ListBandPresentation>() {
  return "frame";
}
template <>
const char* label<SavedOptionDialog>() {
  return "saved";
}
#include "methods.inc"

struct Under {
  bool pixels = true;
  int prepares = 0, refuse = 0;
  size_t plan = 5000;
  bool lost = false;
  std::vector<uint8_t> strip = std::vector<uint8_t>(80 * 99);
};
static const DetachedRows::Operations under{[](void* p, int first, int count) -> const uint8_t* {
                                              auto& u = *static_cast<Under*>(p);
                                              printf("page band %d %d\n", first, count);
                                              if (u.lost) return nullptr;
                                              assert(u.pixels);
                                              for (int i = 0; i < count * 99; ++i) u.strip[i] = uint8_t(first * 7 + i);
                                              return u.strip.data();
                                            },
                                            [](void* p) {
                                              note("release page", 0);
                                              delete static_cast<Under*>(p);
                                            },
                                            [](void* p) {
                                              auto& u = *static_cast<Under*>(p);
                                              note("prepare page", ++u.prepares);
                                              return u.pixels = u.prepares != u.refuse;
                                            },
                                            [](void* p) {
                                              note("page pixels", 0);
                                              static_cast<Under*>(p)->pixels = false;
                                            },
                                            nullptr,
                                            [](void* p) { return static_cast<Under*>(p)->plan; }};

extern "C" bool xp_option_page_wrap(DetachedRows&, const OptionPopup*, int, bool);
extern "C" bool probe_submit(const PresentationSource*, const OptionPopup*);
extern "C" void probe_deliver(void*, const DetachedRows::Operations*, PresentationSource::Use, void*, DetachedRows*);
extern "C" void xp_native_splash_adopt(DetachedRows* out, void* owner, const DetachedRows::Operations* ops) {
  out->adopt(owner, *ops);
}

static void read(const DetachedRows& rows) {
  for (int first : {0, 80, 448}) {
    const int count = first == 448 ? 16 : 80;
    const auto* band = rows.band(first, count);
    unsigned hash = 2166136261u;
    if (band)
      for (int i = 0; i < count * 99; ++i) hash = (hash ^ band[i]) * 16777619u;
    printf("band %d %d %08x\n", first, count, band ? hash : 0);
  }
  note("plan bytes", rows.planBytes());
}

static void wrap(int denied, bool repeat, int refuse, size_t plan, bool white = false) {
  printf("wrap deny=%d repeat=%d refuse=%d plan=%zu white=%d\n", denied, repeat, refuse, plan, white);
  deny = denied;
  attempts = 0;
  turned = 3;
  DetachedRows page;
  page.allowChangedSource = page.forSleep = true;
  Under* u = nullptr;
  if (!white) {
    u = new Under;
    u->refuse = refuse;
    u->plan = plan;
    page.adopt(u, under);
  }
  auto live = std::make_unique<OptionPopup>();
  const bool ok = rust ? xp_option_page_wrap(page, live.get(), 0, repeat) : live->wrapRows(page, 0, repeat);
  printf("wrapped %d held %d flags %d %d\n", ok, bool(page), page.allowChangedSource, page.forSleep);
  assert(turned == 3);
  if (!ok) return;
  // The live widget ends here. Every later read uses copied labels.
  live->title = "changed";
  live.reset();
  read(page);
  if (u) {
    u->lost = true;
    read(page);
    u->lost = false;
  }
  assert(!page.redrawScratch() && !page.allBandsPrepared() && page.canReleasePixels() == repeat);
  for (int i = 0; repeat && i < 2; ++i) {
    page.releasePixels();
    note("plan bytes", page.planBytes());
    turned = 1;  // The screen can turn between two sleep captures.
    const bool ready = page.prepare();
    note("prepared", ready);
    assert(turned == 1);
    if (!ready) return;
    assert(page.prepare());
    read(page);
  }
}

static void submit(int mode) {
  printf("submit %d\n", mode);
  static int kind;
  kind = mode;
  OptionPopup popup;
  popup.selected = 5;
  PresentationSource source{
      &popup, [](void* owner, PresentationSource::Use use, void* context, DetachedRows* out, bool repeat) {
        assert(!out && !repeat && use);
        if (kind == 0) return false;
        // Dictionary rows offer a dialog without pixels.
        PresentationRows rows{owner, nullptr};
        if (kind > 1)
          rows.popup = [](void* p, const PopupRequest& r) {
            assert(r.options == p && !r.message);
            printf("request %d bounds %d %d %d %d\n", r.progress, r.bounds.x, r.bounds.y, r.bounds.w, r.bounds.h);
            if (kind == 2) return false;
            r.refresh(renderer);
            return true;
          };
        use(context, rows);
        return true;
      }};
  bool drawn;
  if (rust) {
    drawn = probe_submit(&source, &popup);
  } else {
#include "request.inc"
    drawn = request(&source, &popup, popup.selected, [](const GfxRenderer&) { refresh_panel(2); });
  }
  note("drawn", drawn);
}

static void deliver(bool detach, bool lost) {
  printf("deliver %d lost %d\n", detach, lost);
  auto* u = new Under;
  u->lost = lost;
  DetachedRows out;
  if (detach) out.forSleep = true;
  const PresentationSource::Use use = [](void* p, PresentationRows& rows) {
    note("visit", rows.popup || rows.redrawScratch);
    uint8_t copy[80 * 99 + 1];
    memset(copy, 170, sizeof copy);
    note("painted", rows.paintRows(copy, 80, 16));
    unsigned sum = 0;
    for (auto b : copy) sum = sum * 31 + b;
    printf("copied %08x\n", sum);
    auto* same = static_cast<Under*>(p)->strip.data();
    note("same strip", rows.paintRows(same, 0, 80));
  };
  if (rust) {
    probe_deliver(u, &under, use, u, detach ? &out : nullptr);
  } else {
    DetachedRows rows;
    rows.adopt(u, under);
    PresentationSource::deliver(rows, use, u, detach ? &out : nullptr);
  }
  printf("held %d sleep %d\n", bool(out), out.forSleep);
}

int main(int argc, char**) {
  rust = argc > 1;
  for (int mode : {0, 1, 2, 3}) submit(mode);
  for (bool detach : {false, true})
    for (bool lost : {false, true}) deliver(detach, lost);
  for (bool repeat : {false, true}) {
    // Every allocation in turn, including those of the second preparation.
    for (int denied = 0; denied <= 13; ++denied) wrap(denied, repeat, 0, 5000);
    for (int refuse = 1; refuse <= 3; ++refuse) wrap(0, repeat, refuse, 5000);
    for (size_t plan : {0, 24 * 1024 - 1, 24 * 1024, 30000}) wrap(0, repeat, 0, plan);
    wrap(0, repeat, 0, 0, true);
  }
}
