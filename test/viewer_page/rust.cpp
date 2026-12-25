// app/viewer/pack.rs and app/viewer/page.rs.
#include <HalStorage.h>
#include <Memory.h>

#include "../bmp_to_bmp/OwnedBitmap.h"
#include "case.h"

extern "C" {
void* xp_test_viewer_pack(XpBitmap*, HalFile*, const XpGlyphTarget*, bool absolute, bool dither, bool inverted,
                          bool* shortage);
void* xp_test_viewer_page(const XpGlyphTarget*, const int32_t* area, bool gray, bool absolute, uint8_t packing);
bool xp_test_viewer_page_paint(void*, const XpGlyphTarget*, uint8_t pass);
uint32_t xp_test_viewer_page_generation(void*, uint8_t orientation);
bool xp_viewer_page_write(void*, uint32_t, const uint8_t*, size_t);
uint8_t* xp_viewer_page_edge(void*, uint8_t pass);
void xp_viewer_page_release(void*);
}

namespace {
struct Reader : OwnedBitmap {
  using OwnedBitmap::OwnedBitmap;
  XpBitmap* raw() { return &state; }
};
}  // namespace

void runRust(const PageCase& c) {
  HalFile file;
  Reader reader(file, c.dithered, c.original);
  bool shortage = false;
  void* raw = nullptr;
  if (c.bytes.empty()) {
    const int32_t area[] = {c.x, c.y, c.width, c.height};
    raw = xp_test_viewer_page(&c.target, area, c.gray, c.absolute, !c.gray);
    shortage = !raw;
  } else {
    const auto parsed = reader.parseHeaders();
    trace.put(static_cast<int>(parsed));
    if (parsed != BmpReaderError::Ok) return;
    raw = xp_test_viewer_pack(reader.raw(), &file, &c.target, c.absolute, !c.dithered, c.inverted, &shortage);
  }
  std::unique_ptr<void, void (*)(void*)> page(raw, xp_viewer_page_release);
  if (!c.bytes.empty() && (c.again || shortage)) {
    trace.put(raw != nullptr);
    page.reset();
    shortage = false;
    trace.put(static_cast<int>(reader.rewindToData()));
    raw = xp_test_viewer_pack(reader.raw(), &file, &c.target, c.absolute, !c.dithered, c.inverted, &shortage);
    page.reset(raw);
  }
  trace.put(raw != nullptr);
  trace.put(shortage);
  if (!raw) return;
  for (const auto& w : c.writes) trace.put(xp_viewer_page_write(raw, w.op, w.bytes.data(), w.bytes.size()));
  auto band = c.target;
  std::vector<uint8_t> pixels(band.bufferLen);
  band.buffer = pixels.data();
  trace.put(xp_test_viewer_page_paint(raw, &band, 0));
  if (c.hints)
    for (int pass = 0; pass < 3; ++pass) {
      auto* edge = xp_viewer_page_edge(raw, pass);
      if (!edge) return trace.put(-1);
      for (int i = 0; i < c.target.height * 8; ++i) edge[i] = i * 37 + pass;
    }
  trace.put(xp_test_viewer_page_generation(raw, c.target.orientation));
  paintBands(c, [&](const XpGlyphTarget& target, uint8_t pass) { xp_test_viewer_page_paint(raw, &target, pass); });
}
