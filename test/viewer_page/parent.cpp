// The viewer page as it was at 6d07ff598. CMake renames Bitmap to ParentBitmap.
#include <HalStorage.h>

#include "case.h"
#include "reference/ViewerImagePresentation.h"

namespace {
struct ViewerBitmap {
  HalFile file;
  Bitmap source;
  ViewerBitmap(bool dither, bool original) : source(file, dither, original) {}
};

// `pack` of src/activities/util/ViewerPhysical.cpp.
ViewerPage* pack(ViewerBitmap* file, const PageCase& s, bool enable, bool* shortage) {
  using Packing = ViewerImagePresentation::Packing;
  if (!file) {
    auto page = makeUniqueNoThrow<ViewerPage>(renderer, s.x, s.y, s.width, s.height, s.gray,
                                              s.gray ? Packing::TwoBit : Packing::Monochrome, s.absolute);
    if (page && page->allocate(true)) return page.release();
    *shortage = true;
    return nullptr;
  }
  auto& source = file->source;
  if (enable && source.setDithering(true) != BmpReaderError::Ok) {
    *shortage = true;
    return nullptr;
  }
  const ScopedCleanup cleanup{[&] {
    if (enable) source.setDithering(false);
  }};
  const int x = s.x, y = s.y;
  const PlacedSleepBitmap placement(source, renderer, x, y, 0, 0);
  const bool scaled = placement.width != source.getWidth() || placement.height != source.getHeight();

  const bool invertBitmap = display.isInverted();
  const auto packing = scaled && source.hasGreyscale() && !invertBitmap ? Packing::ScaledGray : Packing::TwoBit;
  auto page = makeUniqueNoThrow<ViewerPage>(renderer, x, y, placement.width, placement.height, source.hasGreyscale(),
                                            packing, s.absolute);
  if (!page || !page->allocate(true)) {
    *shortage = true;
    return {};
  }
  if (!(scaled ? page->readPlacedBitmap(source, placement) : page->readBitmap(source))) {
    *shortage = page->output.shortage;
    return {};
  }
  if (invertBitmap) page->flattenCover(true, 0, placement.height);
  return page.release();
}
}  // namespace

void runParent(const PageCase& c) {
  renderer.target = c.target;
  display.inverted = c.inverted;
  ViewerBitmap file(c.dithered, c.original);
  bool shortage = false;
  if (!c.bytes.empty()) {
    const auto parsed = file.source.parseHeaders();
    trace.put(static_cast<int>(parsed));
    if (parsed != BmpReaderError::Ok) return;
  }
  std::unique_ptr<ViewerPage> page(pack(c.bytes.empty() ? nullptr : &file, c, !c.dithered, &shortage));
  if (!c.bytes.empty() && (c.again || shortage)) {
    trace.put(page != nullptr);
    page.reset();
    shortage = false;
    trace.put(static_cast<int>(file.source.rewindToData()));
    page.reset(pack(&file, c, !c.dithered, &shortage));
  }
  trace.put(page != nullptr);
  trace.put(shortage);
  if (!page) return;
  page->rows = xp_viewer_packed_rows;
  auto& out = page->output;
  for (const auto& w : c.writes) trace.put(out.io(out.context, w.op, w.bytes.data(), w.bytes.size()));
  trace.put(page->complete);
  if (c.hints)
    for (int pass = 0; pass < 3; ++pass) {
      page->hints[pass] = makeUniqueNoThrow<uint8_t[]>(c.target.height * 8);
      if (!page->hints[pass]) return trace.put(-1);
      for (int i = 0; i < c.target.height * 8; ++i) page->hints[pass][i] = i * 37 + pass;
    }
  trace.put(page->imageGeneration());
  paintBands(c, [&](const XpGlyphTarget& band, uint8_t pass) { ViewerPage::raster(page.get(), band, pass); });
}
