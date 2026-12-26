#include <cstdint>
#include <cstdio>
#include <cstring>
#include <string>
namespace library {
struct ClixHeader {
  uint8_t bytes[64];
};
}  // namespace library

struct HalFile {
  int fault;
  std::string trace;
  bool isOpen() {
    trace += "o";
    return fault != 1;
  }
  bool seekSet(uint32_t) {
    trace += "s";
    return fault != 2;
  }
  int read(uint8_t* data, size_t n) {
    trace += "r";
    return fault == 3 ? -1 : static_cast<int>(n) - (fault == 4);
  }
  uint64_t fileSize64() {
    trace += "z";
    return 12345678901ULL;
  }
};
struct XpAppPoint {
  int x, y;
};
struct Output {
  void fillPolygon(const int* xs, const int* ys, int n, bool ink) {
    for (int i = 0; i < n; ++i) printf("%d %d ", xs[i], ys[i]);
    printf("%d\n", ink);
  }
};
static Output output;
static Output* target = &output;

// ORIGINALS

int main() {
  int x, y, w, h, paint, fault;
  while (scanf("%d%d%d%d%d%d", &x, &y, &w, &h, &paint, &fault) == 6) {
    HalFile file{fault, {}};
    uint8_t bytes[64]{};
    const auto size = library_count(&file, bytes);
    const auto ok = library_row(&file, w, bytes, paint % 65);
    printf("%llu %d %s ", static_cast<unsigned long long>(size), ok, file.trace.c_str());
    XpAppPoint points[] = {{x, y}, {x + w, y}, {x + w, y + h}, {x + w / 2, y + h - h / 3}, {x, y + h}};
    polygon_draw(points, 5, paint == 1);
  }
}
