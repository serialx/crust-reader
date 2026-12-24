#include <cstdio>
#include <cstdlib>

#include "../Deliver.h"
#include "Layout.h"

extern "C" {
bool h4_visit(const PresentationSource*, PresentationSource::Use, void*);
bool h4_capture(const PresentationSource*, DetachedRows*, bool);
bool h4_paint(const PresentationRows*, uint8_t*, uint8_t*);
void h4_failed_prepare(DetachedRows*, const uint32_t*);
void h4_read(DetachedRows*, uint8_t*, bool);

void h4_take(DetachedRows* rows, void** owner, const DetachedRows::Operations** operations) {
  rows->take(*owner, *operations);
}
}

namespace {
#define CHECK(expr)                                      \
  do {                                                   \
    if (!(expr)) {                                       \
      std::fprintf(stderr, "%d: %s\n", __LINE__, #expr); \
      std::abort();                                      \
    }                                                    \
  } while (false)

// The counters outlive the handle so a missed or duplicate release stays observable.
struct Frame {
  uint8_t pixels[residentpanel::maxStride]{};
  uint32_t releases = 0;
  int prepares = 0;
  int discarded = 0;
  int reads = 0;
  bool refuse = false;
  bool ready = true;

  static const uint8_t* band(void* raw, int first, int count) {
    auto& f = *static_cast<Frame*>(raw);
    CHECK(f.ready && !f.releases && count == 1);
    ++f.reads;
    memset(f.pixels, first, residentpanel::stride());
    return f.pixels;
  }
  static void release(void* raw) {
    auto& f = *static_cast<Frame*>(raw);
    CHECK(++f.releases == 1);
  }
  static bool prepare(void* raw) {
    auto& f = *static_cast<Frame*>(raw);
    CHECK(!f.releases);
    ++f.prepares;
    f.ready = !f.refuse;
    return f.ready;
  }
  static void discard(void* raw) {
    auto& f = *static_cast<Frame*>(raw);
    CHECK(f.ready && !f.releases);
    ++f.discarded;
    f.ready = false;
  }
  static uint8_t* scratch(void* raw) { return static_cast<Frame*>(raw)->pixels; }
  static constexpr DetachedRows::Operations ONCE{band, release};
  static constexpr DetachedRows::Operations REPEAT{band,
                                                   release,
                                                   prepare,
                                                   discard,
                                                   scratch,
#if FREEINK_DEVICE_X3
                                                   [](void*) -> size_t { return 24560; },
#endif
                                                   true};
};

void failedPrepare(bool rust) {
  Frame frame;
  frame.refuse = true;
  {
    DetachedRows rows;
    rows.adopt(&frame, Frame::REPEAT);
    if (rust) {
      h4_failed_prepare(&rows, &frame.releases);
    } else {
      CHECK(!rows.prepare());
    }
    CHECK(!rows && frame.releases == 1);
    CHECK(!rows.prepare() && !rows.releasePixels() && !rows.redrawScratch());
    rows.reset();
  }
  CHECK(frame.releases == 1 && frame.prepares == 1 && !frame.reads && !frame.discarded);
}

struct Capture {
  Frame frame;
  bool quick, sleep, repeat;
  int calls = 0;
  static bool replay(void* raw, PresentationSource::Use use, void* context, DetachedRows* out, bool repeat) {
    auto& c = *static_cast<Capture*>(raw);
    ++c.calls;
    CHECK(!use && !context && out && !*out);
    CHECK(out->allowChangedSource == c.quick && out->forSleep == c.sleep && repeat == c.repeat);
    out->adopt(&c.frame, repeat ? Frame::REPEAT : Frame::ONCE);
    return true;
  }
};

void detached(bool quick, bool sleep, bool repeat) {
  Capture capture{{}, quick, sleep, repeat};
  PresentationSource source{&capture, Capture::replay};
  CHECK(!h4_visit(&source, nullptr, &capture));
  CHECK(!h4_capture(&source, nullptr, repeat));
  CHECK(!capture.calls);
  {
    DetachedRows rows;
    rows.allowChangedSource = quick;
    rows.forSleep = sleep;
    CHECK(h4_capture(&source, &rows, repeat));
    CHECK(rows && capture.calls == 1);
    h4_read(&rows, capture.frame.pixels, repeat);
    CHECK(!rows);
  }
  const auto& frame = capture.frame;
  CHECK(frame.releases == 1 && frame.reads == (repeat ? 2 : 1));
  CHECK(frame.prepares == (repeat ? 2 : 0) && frame.discarded == (repeat ? 1 : 0));
}

struct Receipt final : OwnedPresentation {
  Frame& frame;
  bool& destroyed;
  Receipt(Frame& frame, bool& destroyed) : OwnedPresentation(KIND), frame(frame), destroyed(destroyed) {}
  ~Receipt() { destroyed = true; }
  static bool rows(OwnedPresentation* self, Use use, void* context, DetachedRows* out, bool repeat) {
    CHECK(use && !out && !repeat);
    DetachedRows loan;
    loan.adopt(&static_cast<Receipt*>(self)->frame, Frame::REPEAT);
    deliverRows(loan, use, context, out);
    return true;
  }
  static constexpr Operations KIND{rows, destroy<Receipt>};
};

struct Replacement {
  Frame before, after;
  bool oldGone = false, nextGone = false;
  Receipt* holder;
  Receipt* next;
  int visits = 0;

  static void paint(void* raw, PresentationRows& rows) {
    auto& r = *static_cast<Replacement*>(raw);
    ++r.visits;
    CHECK(!r.oldGone && !r.nextGone);
    CHECK(h4_paint(&rows, r.after.pixels, r.after.pixels));
    CHECK(r.after.pixels[0] == 7);
  }

  static void replace(void* raw, PresentationRows& rows) {
    auto& r = *static_cast<Replacement*>(raw);
    ++r.visits;
    r.holder->replaceUnderlay(r.next);
    r.next->release();
    CHECK(!r.oldGone && !r.nextGone && r.holder->root() == r.next);
    CHECK(h4_visit(r.holder->root(), paint, raw));
    CHECK(!r.oldGone && !r.before.releases && r.after.releases == 1);
    uint8_t dest[residentpanel::maxStride]{};
    CHECK(h4_paint(&rows, dest, r.before.pixels));
    CHECK(dest[0] == 7 && dest[residentpanel::stride() - 1] == 7);
  }
};

void reentrantReplacement() {
  Replacement r{};
  Frame unused;
  bool holderGone = false;
  r.holder = new Receipt(unused, holderGone);
  auto* old = new Receipt(r.before, r.oldGone);
  r.next = new Receipt(r.after, r.nextGone);
  r.holder->replaceUnderlay(old);
  old->release();  // Only the holder pins the old receipt before the call.
  CHECK(!r.oldGone && r.holder->root() == old);
  CHECK(h4_visit(r.holder->root(), Replacement::replace, &r));
  CHECK(r.visits == 2 && r.oldGone && !r.nextGone);
  CHECK(r.before.releases == 1 && r.before.reads == 1 && r.after.reads == 1);
  r.holder->release();
  CHECK(holderGone && r.nextGone);
}
}  // namespace

int main() {
  detached(false, false, false);
  detached(true, true, false);
  detached(false, true, true);
  failedPrepare(false);
  failedPrepare(true);
  reentrantReplacement();
}
