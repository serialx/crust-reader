// Exercise the original and ported hint painters on the same page with a
// deterministic theme. The only legal differences lie in the final eight bytes.
#include <algorithm>
#include <array>
#include <cstdio>
#include <cstring>
#include <vector>

#include "../viewer_page/Fixture.h"

extern "C" {
uint8_t* xp_viewer_page_edge(void*, uint8_t);
}

namespace {
constexpr int bandRows = 16, EDGE = 8;
using Bytes = std::vector<uint8_t>;
void draw(XpGlyphTarget& band, bool spill) {
  for (int r = 0; r < band.rows; ++r) {
    auto* end = band.buffer + (r + 1) * band.stride;
    for (int i = 1; i <= EDGE; ++i) end[-i] ^= (band.originY + r + 1) * i;
    if (spill && band.originY + r == band.height - 1) end[-EDGE - 1] ^= 1;
  }
}

bool original(ViewerFixture& fixture, void* background, XpGlyphTarget band, int pass, bool spill) {
  const int panelStride = band.stride;
  auto* edge = xp_viewer_page_edge(fixture.page, pass);
  if (!edge) return false;
  for (int first = 0; first < band.height; first += bandRows) {
    const int count = std::min(bandRows, band.height - first);
    band.originY = first;
    band.rows = count;
    band.bufferLen = count * panelStride;
    xp_test_viewer_page_paint(background, &band, pass);
    auto* before = band.buffer + bandRows * panelStride;
    memcpy(before, band.buffer, band.bufferLen);
    draw(band, spill);
    for (int r = 0; r < count; ++r) {
      const int offset = panelStride * r;
      const uint8_t* after = band.buffer + offset;
      if (memcmp(before + offset, after, panelStride - EDGE) != 0) return false;
      memcpy(edge + (first + r) * EDGE, after + panelStride - EDGE, EDGE);
    }
  }
  return true;
}

bool port(ViewerFixture& fixture, void*, XpGlyphTarget band, int pass, bool spill) {
  band.rows = 0;
  while (fixture.next(fixture.page, &band, pass)) {
    if (!band.rows) return true;
    draw(band, spill);
  }
  return false;
}
}  // namespace

int main() {
  for (int stride : {99, 100})
    for (int height : {1, 15, 16, 17, 528, 599, 600})
      for (int orientation = 0; orientation < 4; ++orientation)
        for (bool absolute : {false, true})
          for (bool spill : {false, true}) {
            XpGlyphTarget band{};
            band.stride = stride;
            band.width = stride * 8;
            band.rows = band.height = height;
            band.orientation = orientation;
            Bytes work(stride * bandRows * 2);
            const int32_t area[] = {0, 0, 1, 1};
            auto page = xp_test_viewer_page(&band, area, true, absolute, 0);
            // This identical page never gets an edge. Painting it yields the
            // original image under the hints, including the partial last band.
            auto background = xp_test_viewer_page(&band, area, true, absolute, 0);
            if (!page.page || !background.page) return 1;
            for (int pass = 0; pass < 3; ++pass) {
              Bytes expected;
              for (auto paint : {original, port}) {
                band.buffer = work.data();
                if (paint(page, background.page, band, pass, spill) == spill) return 2;
                Bytes pixels(stride * height);
                band.buffer = pixels.data();
                band.bufferLen = pixels.size();
                xp_test_viewer_page_paint(page.page, &band, pass);
                if (paint == original)
                  expected = pixels;
                else if (expected != pixels)
                  return 3;
              }
            }
            background.release(background.page);
            page.release(page.page);
          }
}
