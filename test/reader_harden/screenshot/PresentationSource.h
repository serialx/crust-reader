#pragma once
#include <HalStorage.h>

#include <algorithm>
#include <cstring>

namespace residentpanel {
inline int panelWidth = 792;
inline int width() { return panelWidth; }
inline int height() { return width() == 792 ? 528 : 480; }
inline int stride() { return width() / 8; }
}  // namespace residentpanel
inline std::vector<uint8_t> plane(residentpanel::stride() * residentpanel::height());
inline int paints;
struct PresentationRows {
  bool paintRows(uint8_t* dst, int first, int count) const {
    assert(first >= 0 && count > 0 && count <= 80 && first + count <= residentpanel::height());
    // Like the dictionary rows, accept only a whole band.
    if (first % 80 || count != std::min(80, residentpanel::height() - first)) return false;
    if (fault == Fault::Paint) return false;
    ++paints;
    memcpy(dst, plane.data() + first * residentpanel::stride(), count * residentpanel::stride());
    return true;
  }
};
struct PresentationSource {
  bool withPresentationRows(void (*visit)(void*, PresentationRows&), void* context) const {
    events.emplace_back("borrow");
    PresentationRows rows;
    visit(context, rows);
    assert(!openFile);
    events.emplace_back("release");
    return true;
  }
};
