#include <PresentationSource.h>

#include <array>
#include <cassert>

static uint8_t orientation, captured, fail;
static int images, strips, builds, visits;
extern "C" uint8_t angle() { return orientation; }
extern "C" void rotate(uint8_t value) { orientation = value; }
extern "C" uint8_t failure() { return fail; }
extern "C" void dropped() { ++images; }
extern "C" bool exercise(void*, bool, PresentationSource::Use, DetachedRows*);
extern "C" void xp_native_splash_adopt(DetachedRows* out, void* owner, const DetachedRows::Operations* ops) {
  out->adopt(owner, *ops);
}

constexpr int XP_SIMPLE_KEYBOARD = 0;
struct ListBandPresentation {
  using Receipt = std::array<uint32_t, 13>;
};
struct SimpleBands {
  struct Frame {
    void replay(const ListBandPresentation::Receipt& original, bool publish) {
      assert(!publish && original[12] == 73 && orientation == captured);
      ++builds;
    }
    bool reproducesOriginal() { return fail != 4; }
    bool releaseDetachedRows(DetachedRows& rows) {
      if (fail == 5) return false;
      static constexpr DetachedRows::Operations ops{[](void*, int first, int count) -> const uint8_t* {
                                                      static uint8_t pixels[80 * 99];
                                                      memset(pixels, first, count * 99);
                                                      return fail == 6 ? nullptr : pixels;
                                                    },
                                                    [](void*) { ++strips; }};
      rows.adopt(nullptr, ops);
      return true;
    }
  } frame;
  bool prepare(int) { return fail != 3; }
};
#include "freeze.inc"
extern "C" void freeze(KeyboardBinding* binding) {
  SimpleBands frame;
  freezeKeyboard(frame, *binding);
}

static void visit(void*, PresentationRows& rows) {
  ++visits;
  assert(!rows.popup && !rows.redrawScratch);
  uint8_t pixels[199]{};
  assert(rows.paintRows(pixels, 526, 2) && pixels[0] == 14 && pixels[197] == 14 && !pixels[198]);
  assert(!rows.paintRows(pixels, 527, 2) && !rows.paintRows(pixels, -1, 1) && !rows.paintRows(pixels, 0, 81));
  fail = 6;
  assert(!rows.paintRows(pixels, 1, 1));
  fail = 0;
}

int main() {
  ListBandPresentation::Receipt slot{};
  DetachedRows rows;
  assert(!exercise(&slot, false, nullptr, &rows));
  assert(!exercise(&slot, true, nullptr, nullptr) && !exercise(&slot, true, visit, &rows));
  // Home or a new keyboard is current. Neither can lend the old receipt.
  for (fail = 7; fail <= 8; ++fail) {
    assert(!exercise(&slot, true, nullptr, &rows));
    assert(!rows && !images && !builds);
  }
  for (captured = 0; captured < 4; ++captured) {
    slot.back() = 73;
    images = strips = builds = visits = 0;
    orientation = captured;
    for (fail = 1; fail <= 5; ++fail) {
      assert(!exercise(&slot, true, nullptr, &rows));
      assert(!rows && orientation == captured);
    }
    fail = 0;
    assert(images == 3 && strips == 0 && builds == 3);
    assert(exercise(&slot, true, visit, nullptr));
    assert(images == 4 && strips == 1 && visits == 1);
    assert(exercise(&slot, true, nullptr, &rows));
    slot.fill(0);
    orientation = (captured + 1) % 4;
    assert(rows.prepare() && builds == 5 && !rows.redrawScratch() && !rows.planBytes() && !rows.allBandsPrepared());
    assert(rows.releasePixels() && rows.releasePixels() && strips == 2 && !rows.band(0, 1));
    assert(rows.prepare() && builds == 6 && rows.band(13, 1)[0] == 13 && rows.band(3, 1)[0] == 3);
    assert(orientation != captured && rows.releasePixels() && strips == 3);
    fail = 4;
    assert(!rows.prepare() && !rows && images == 5 && strips == 3 && orientation != captured);
  }
}
