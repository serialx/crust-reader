// Use the production row, digest, feed and detachment methods with tiny
// admitted plans. Plan zero paints H3's pattern. The two overlays do not commute.
#include <PresentationSource.h>
#include <xp_ui.h>

#include <algorithm>
#include <cassert>
#include <climits>
#include <memory>

struct XpUiPlan {
  unsigned id;
};
size_t xp_ui_plan_bytes(const XpUiPlan* p) { return 31 + p->id; }
uint32_t xp_ui_plan_signature(const XpUiPlan* p, uint32_t seed) { return (seed ^ p->id) * 16777619u; }
bool xp_ui_plan_replay(const XpUiPlan* p, const XpGlyphTarget* t) {
  assert(t->strip && t->bufferLen == unsigned(t->rows * residentpanel::stride()));
  for (unsigned i = 0; i < t->bufferLen; ++i) {
    unsigned offset = t->originY * residentpanel::stride() + i;
    auto& b = t->buffer[i];
    if (!p->id) b = offset ^ (offset >> 8);
    if (p->id == 1) b += 37;
    if (p->id == 2) b ^= 91;
  }
  return true;
}

namespace BoardConfig {
bool pixel;
bool usesUc8279dBandPath() { return pixel; }
}  // namespace BoardConfig

struct {
  unsigned abandoned = 0;
  void abandonResidentText() { ++abandoned; }
} display;

template <typename T>
auto makeUniqueNoThrow() {
  return std::make_unique<T>();
}

constexpr int bandRows = residentpanel::bandRows;
constexpr size_t planArrayOverhead = 8 + sizeof(size_t);

struct ListBandPresentation {
  struct Frozen;
  using OwnedPlan = std::unique_ptr<XpUiPlan>;
  OwnedPlan listPlan;
  std::unique_ptr<OwnedPlan[]> popupPlans;
  unsigned popupCount = 0, planCapacity = 0, underlayPlanBytes = 0;
  unsigned checkedPopups = UINT_MAX, completedRows = 0, calls = 0;
  XpGlyphTarget target{};
  std::unique_ptr<uint8_t[]> scratch;
  uint8_t* strip() { return scratch.get(); }
  const DetachedRows* detachedUnderlay = nullptr;
  void* rasterOwner = nullptr;
  bool (*raster)(void*, const XpGlyphTarget&) = nullptr;
  bool invert = false, wireInverted = false, complete = true;
  struct {
    bool capture = false;
  } preview;
  struct Receipt {
    uint32_t pixelDigest = 0;
    bool operationDigest = false;
  } receipt, *recording = &receipt, *original = nullptr;

  size_t planBytes() const;
  bool releaseDetachedRows(DetachedRows&);
  bool paintRows(uint8_t*, int, int);
  bool operationSignature(uint32_t&) const;
  bool checkPixels(uint32_t);
  static uint32_t feed(void*, uint8_t*, uint16_t, uint16_t);
};
#include "methods.inc"

static std::unique_ptr<ListBandPresentation> frame;
extern "C" {
void h4_take(DetachedRows* rows, void** owner, const DetachedRows::Operations** operations) {
  rows->take(*owner, *operations);
}

void start(bool invert, bool wire, bool pixel, bool preview, unsigned count) {
  frame = std::make_unique<ListBandPresentation>();
  auto& f = *frame;
  f.scratch = std::make_unique<uint8_t[]>(residentpanel::bandBytes());
  f.invert = invert;
  f.wireInverted = wire;
  f.preview.capture = preview;
  f.listPlan.reset(new XpUiPlan{0});
  f.popupCount = f.planCapacity = count;
  if (count) f.popupPlans = std::make_unique<ListBandPresentation::OwnedPlan[]>(count);
  for (unsigned i = 0; i < count; ++i) f.popupPlans[i].reset(new XpUiPlan{i + 1});
  BoardConfig::pixel = pixel;
  assert(f.paintRows(f.strip(), residentpanel::first(), residentpanel::firstRows()));
  if (!preview) f.receipt.operationDigest = f.operationSignature(f.receipt.pixelDigest);
}

const uint8_t* step(uint16_t y, uint16_t rows, bool wrong, uint32_t* state) {
  auto& f = *frame;
  display.abandoned = 0;
  auto result = f.feed(&f, wrong ? f.strip() + 1 : f.strip(), y, rows);
  state[0] = f.completedRows;
  state[1] = f.receipt.pixelDigest;
  state[2] = f.calls;
  state[3] = f.receipt.operationDigest;
  assert(display.abandoned == (result == XP_DISPLAY_INVALID));
  return result ? nullptr : f.strip();
}

DetachedRows* freeze() {
  static DetachedRows rows;
  auto& f = *frame;
  if (f.preview.capture) {
    assert(!f.releaseDetachedRows(rows));
    frame.reset();
    return nullptr;
  }
  assert(!rows && f.releaseDetachedRows(rows));
  assert(!f.releaseDetachedRows(rows));
  frame.reset();
  return &rows;
}

bool verify(uint32_t expected) { return frame->checkPixels(expected); }
}
