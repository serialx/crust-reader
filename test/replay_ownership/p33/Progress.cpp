// The native progress window over the same cases as progress.rs.
#include <algorithm>
#include <cstdint>
#include <cstdio>
#include <vector>

#include "ProgressWindow.h"

enum Orientation { Portrait, LandscapeClockwise, PortraitInverted, LandscapeCounterClockwise };
#include "window.inc"

int main() {
  static const int rects[][4] = {{0, 700, 480, 60}, {8, 100, 16, 2},  {3, 5, 9, 11},      {0, 0, 480, 800},
                                 {0, 0, 1, 1},      {-5, -7, 20, 20}, {470, 790, 40, 40}, {900, 900, 5, 5},
                                 {10, 10, 0, 5},    {10, 10, 5, -1},  {1, 79, 7, 82},     {0, 720, 480, 80}};
  std::vector<uint8_t> strip(100 * 80);
  for (int height : {480, 528}) {
    for (int turn = 0; turn < 4; ++turn) {
      for (const auto& r : rects) {
        const auto w = screenRectToAlignedMemRect(Orientation(turn), r[0], r[1], r[2], r[3], 800, height);
        if (w.valid)
          printf("Some(Window { x: %d, y: %d, w: %d, h: %d })", w.x, w.y, w.w, w.h);
        else
          printf("None");
        // A changed byte at each place, then a refused strip.
        for (int changed : {-1, 0, 99, 14 * 100 + 50, 300 * 100, 300 * 100 + 62, 300 * 100 + 99, 479 * 100 + 99, -2}) {
          const auto value = ProgressWindow::outside(w, 100, height, 80, [&](int first, int rows) -> const uint8_t* {
            if (changed == -1) printf(" %d", first);
            if (changed == -2 && first == 160) return nullptr;
            for (int i = 0; i < rows * 100; ++i)
              strip[i] = uint8_t((first * 100 + i) * 7 + (first * 100 + i == changed));
            return strip.data();
          });
          printf(" %u", value);
        }
        printf("\n");
      }
    }
  }
}
