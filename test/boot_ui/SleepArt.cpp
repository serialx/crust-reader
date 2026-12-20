// Compile the native alpha scan and placed-row loops against deterministic file rows.
#include <algorithm>
#include <bit>
#include <cmath>
#include <cstdint>
#include <iostream>
#include <limits>
#include <memory>
#include <vector>

#define LOG_ERR(...) (void)0
constexpr uint8_t MIN_VISIBLE_ALPHA = 8;
struct GfxRenderer {
  int width, height;
  int getScreenWidth() const { return width; }
  int getScreenHeight() const { return height; }
};
struct BitmapPlacement {
  int x, y;
  float cropX, cropY;
};
struct HalFile {
  std::vector<uint8_t> bytes;
  size_t pos = 0;
  explicit operator bool() const { return true; }
  bool seek(size_t to) {
    std::cout << "s" << to;
    pos = to;
    return true;
  }
  void seekCur(size_t n) { pos += n; }
  int read() { return pos < bytes.size() ? bytes[pos++] : -1; }
  int read(uint8_t* out, size_t n) {
    std::cout << "r" << pos;
    if (pos + n > bytes.size()) return -1;
    std::copy_n(bytes.data() + pos, n, out);
    pos += n;
    return int(n);
  }
};
enum class BmpReaderError { Ok, OomRowBuffer, OomDitherer, ShortRead };
struct Bitmap {
  int width, height, bits, topDown, fail, row = 0;
  int getWidth() const { return width; }
  int getHeight() const { return height; }
  int getRowBytes() const { return (width * bits + 31) / 32 * 4; }
  bool isTopDown() const { return topDown; }
  bool is1Bit() const { return bits == 1; }
  bool seekUnditheredRow(int i) {
    std::cout << "s" << i;
    row = i;
    return true;
  }
  BmpReaderError readNextRow(uint8_t* packed, uint8_t*) {
    std::cout << "r" << row;
    if (row == fail) return BmpReaderError::ShortRead;
    for (int i = 0; i < (width + 3) / 4; ++i) packed[i] = uint8_t(73 * row + 29 * i + 3);
    ++row;
    return BmpReaderError::Ok;
  }
};
template <class T>
auto makeUniqueNoThrow(size_t n) {
  return std::make_unique<T>(n);
}
#include "SleepPlanes.h"
#include "painters.inc"

// Uses the extracted alpha reader from painters.inc.
#include "SleepTransactions.h"

void pixel(void*, int x, int y, uint8_t level) { std::cout << "p" << x << "," << y << "," << int(level); }
int main() {
  transactions::run();
  planes();
  Bitmap b{};
  GfxRenderer screen{};
  BitmapPlacement p{};
  int first, end, white;
  uint32_t cx, cy;
  while (std::cin >> b.width >> b.height >> b.bits >> b.topDown >> b.fail >> screen.width >> screen.height >> p.x >>
         p.y >> cx >> cy >> first >> end >> white) {
    p.cropX = std::bit_cast<float>(cx);
    p.cropY = std::bit_cast<float>(cy);
    b.row = 0;
    if (b.bits != 32) {
      PlacedSleepBitmap placed(b, screen, p.x, p.y, p.cropX, p.cropY);
      const bool ok = placed.read(b, white, nullptr, pixel, nullptr, first, end);
      std::cout << (ok ? "ok" : "err") << "\n";
      continue;
    }
    HalFile file;
    int length;
    std::cin >> length;
    for (int i = 0; i < length; ++i) {
      unsigned byte;
      std::cin >> byte;
      file.bytes.push_back(uint8_t(byte));
    }
    OverlayBmpInfo info;
    if (!parseOverlayBmpHeader(file, info, false)) {
      std::cout << "regular\n";
      continue;
    }
    std::vector<uint8_t> row(info.rowBytes);
    switch (scanForUsefulAlpha(file, info, row.data())) {
      case AlphaScanResult::Useful: {
        bool ok = readTransparentOverlay(file, info, p, screen, row.data(),
                                         [](int x, int y, uint8_t level) { pixel(nullptr, x, y, level); });
        std::cout << (ok ? "ok" : "err") << "\n";
        break;
      }
      case AlphaScanResult::NotUseful:
        std::cout << "regular\n";
        break;
      case AlphaScanResult::Error:
        std::cout << "err\n";
        break;
    }
  }
}
