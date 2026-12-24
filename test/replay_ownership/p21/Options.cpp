// The native and the Rust submit and deliver steps run the same scenarios. The page dialog
// has only its Rust owner. check.py compares the ordered traces.
#include <Memory.h>
#include <PresentationSource.h>
#include <xp_ffi.h>

#include <array>
#include <cassert>
#include <cstdio>
#include <string>
#include <vector>

#include "../Deliver.h"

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
void set_orientation(int value) { turned = value; }
void refresh_panel(uint8_t mode) { note("refresh", mode); }
}
struct Rect {
  int x = 0, y = 0, w = 0, h = 0;
};
class GfxRenderer {
} renderer;

template <class T>
const char* label();
template <class T, class... Args>
std::unique_ptr<T> allocate(Args&&... args) {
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

extern "C" bool probe_wrap(DetachedRows&, const DetachedRows::Operations&, void*, const OptionPopup*, int, bool);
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

static void wrap(int denied, bool repeat, int refuse, size_t plan) {
  printf("wrap deny=%d repeat=%d refuse=%d plan=%zu\n", denied, repeat, refuse, plan);
  deny = denied;
  attempts = 0;
  turned = 3;
  DetachedRows page;
  page.allowChangedSource = page.forSleep = true;
  auto* u = new Under;
  u->refuse = refuse;
  u->plan = plan;
  auto live = std::make_unique<OptionPopup>();
  const bool ok = probe_wrap(page, under, u, live.get(), 0, repeat);
  printf("wrapped %d held %d flags %d %d\n", ok, bool(page), page.allowChangedSource, page.forSleep);
  assert(turned == 3);
  if (!ok) return;
  // The live widget ends here. Every later read uses copied labels.
  live->title = "changed";
  live.reset();
  read(page);
  u->lost = true;
  read(page);
  u->lost = false;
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
    deliverRows(rows, use, u, detach ? &out : nullptr);
  }
  printf("held %d sleep %d\n", bool(out), out.forSleep);
}

int main(int argc, char**) {
  rust = argc > 1;
  for (int mode : {0, 1, 2, 3}) submit(mode);
  for (bool detach : {false, true})
    for (bool lost : {false, true}) deliver(detach, lost);
  if (!rust) return 0;
  for (bool repeat : {false, true}) {
    // Every allocation in turn, including those of the second preparation.
    for (int denied = 0; denied <= 13; ++denied) wrap(denied, repeat, 0, 5000);
    for (int refuse = 1; refuse <= 3; ++refuse) wrap(0, repeat, refuse, 5000);
    for (size_t plan : {0, 24 * 1024 - 1, 24 * 1024, 30000}) wrap(0, repeat, 0, plan);
  }
}
