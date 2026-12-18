#include <xp_app.h>
#include <xp_page_paint.h>

#include <algorithm>
#include <array>
#include <cassert>

extern "C" bool xp_app_test_thumbnail(void*, XpAppBitmapInfo, XpUiRect, int32_t, const XpPageTarget*, XpUiPlan*);

namespace {
constexpr int W = 48, H = 40, STRIDE = W / 8;
using Frame = std::array<uint8_t, H * STRIDE>;
struct Source {
  int reads = 0;
  int available = 23;
  bool topDown = true;
};
int level(int x, int y) { return (3 * x + y / 2) % 4; }
}  // namespace

// The decoder lends 29 pixels packed into eight bytes. Poison the unused bits with ink.
extern "C" bool xp_native_home_thumbnail_rows(void* raw, int32_t top, int32_t, void* ctx,
                                              void (*consume)(void*, int32_t, const uint8_t*)) {
  auto& source = *static_cast<Source*>(raw);
  for (int i = 0; i < 23; ++i) {
    if (source.reads++ >= source.available) return false;
    const int y = source.topDown ? i : 22 - i;
    uint8_t packed[8]{};
    for (int x = 0; x < 29; ++x) packed[x / 4] |= level(x, y) << (6 - 2 * (x % 4));
    consume(ctx, top + y, packed);
  }
  return true;
}

void checkHomeThumbnail() {
  Frame direct{}, replay{}, expected{};
  XpPageTarget target{};
  auto& g = target.glyphs;
  g = {direct.data(), direct.size(), W, H, STRIDE, 0, H, {3, 4, 38, 35}, 0, 0, 0, 0, 0};
  for (uint8_t orientation = 0; orientation < 4; ++orientation) {
    g.orientation = orientation;
    for (auto slot : std::array<XpUiRect, 3>{{{2, 3, 19, 16}, {0, 0, 34, 29}, {-40, 1, 10, 10}}}) {
      for (int depth : {1, 2, 4, 8, 24, 32}) {
        const XpAppBitmapInfo info{29, 23, 1, uint8_t(depth == 1), uint16_t((29 * depth + 31) / 32 * 4)};
        for (int shift : {0, 3}) {
          const int left = slot.x + (slot.w - 29) / 2 + shift;
          const int top = slot.y + (slot.h - 23) / 2;
          for (bool inverted : {false, true}) {
            target.inverted = inverted;
            direct.fill(0xb7);
            expected = direct;
            for (int y = 0; y < 23; ++y) {
              for (int x = 0; x < 29; ++x) {
                const int lx = left + x, ly = top + y;
                if (lx < 3 || ly < 4 || lx >= 38 || ly >= 35 || lx < slot.x || lx >= slot.x + slot.w || ly < slot.y ||
                    ly >= slot.y + slot.h)
                  continue;
                const int px = std::array{ly, W - 1 - lx, W - 1 - ly, lx}[orientation];
                const int py = std::array{H - 1 - lx, H - 1 - ly, lx, ly}[orientation];
                auto& b = expected[py * STRIDE + px / 8];
                if (level(x, y) < 3) b &= ~(128 >> (px % 8));
                if (inverted) b ^= 128 >> (px % 8);
              }
            }
            Source source{0, 23, shift == 0};
            assert(xp_app_test_thumbnail(&source, info, slot, shift, &target, nullptr));
            assert(source.reads == 23 && direct == expected);
            if (inverted) continue;  // The controller handles polarity for staged masks.
            auto* plan = xp_ui_plan_create(W, H, 24576);
            source.reads = 0;
            assert(plan && xp_app_test_thumbnail(&source, info, slot, shift, &target, plan));
            for (int step : {1, 7, H}) {
              replay.fill(0xb7);
              auto band = g;
              band.strip = 1;
              for (int row = 0; row < H; row += step) {
                band.originY = row;
                band.rows = std::min(step, H - row);
                band.buffer = replay.data() + row * STRIDE;
                band.bufferLen = band.rows * STRIDE;
                assert(xp_ui_plan_replay(plan, &band));
              }
              assert(source.reads == 23 && replay == expected);
            }
            xp_ui_plan_drop(plan);
          }
        }
      }
    }
  }
  const XpAppBitmapInfo info{29, 23, 1, 0, 88};
  const XpUiRect slot{4, 4, 20, 20};
  // Both correction and absolute gray passes write the same bits into a plan as a live target.
  target.inverted = 0;
  for (uint8_t plane : {1, 2}) {
    for (uint8_t absolute : {0, 1}) {
      g.plane = plane;
      g.absolute = absolute;
      direct.fill(0x55);
      replay = direct;
      Source source;
      assert(xp_app_test_thumbnail(&source, info, slot, 3, &target, nullptr));
      source.reads = 0;
      auto* gray = xp_ui_plan_create(W, H, 24576);
      assert(gray && xp_app_test_thumbnail(&source, info, slot, 3, &target, gray));
      auto band = g;
      band.buffer = replay.data();
      band.plane = 0;
      assert(xp_ui_plan_replay(gray, &band) && replay == direct);
      xp_ui_plan_drop(gray);
    }
  }
  g.plane = g.absolute = 0;
  Source shortRead{0, 12};
  assert(!xp_app_test_thumbnail(&shortRead, info, slot, 0, &target, nullptr));
  auto* plan = xp_ui_plan_create(W, H, 24576);
  shortRead.reads = 0;
  assert(!xp_app_test_thumbnail(&shortRead, info, slot, 0, &target, plan));
  assert(!xp_ui_plan_ready(plan) && !xp_ui_plan_replay(plan, &g));
  xp_ui_plan_drop(plan);
  auto* probe = xp_ui_plan_create(W, H, 24576);
  auto* full = xp_ui_plan_create(W, H, xp_ui_plan_bytes(probe));
  xp_ui_plan_drop(probe);
  Source unread;
  assert(full && !xp_app_test_thumbnail(&unread, info, slot, 0, &target, full));
  assert(!xp_ui_plan_ready(full) && unread.reads == 0);
  xp_ui_plan_drop(full);
}
