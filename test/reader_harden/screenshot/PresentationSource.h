#pragma once
#include <HalStorage.h>

#include <cstring>

namespace residentpanel {
inline int width() { return 792; }
inline int height() { return 528; }
inline int stride() { return width() / 8; }
}  // namespace residentpanel
inline std::vector<uint8_t> plane(residentpanel::stride() * residentpanel::height());
struct PresentationRows {
  bool paintRows(uint8_t* dst, int first, int count) {
    assert(first >= 0 && count > 0 && count <= 80 && first + count <= residentpanel::height());
    if (fault == Fault::Paint) return false;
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
