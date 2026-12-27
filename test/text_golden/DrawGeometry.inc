#include <xp_ui_reader_chrome.h>

#include "components/icons/cover.h"

extern "C" const XpReaderIcons XP_READER_ICONS = {nullptr, nullptr, {}, {}, nullptr, nullptr, CoverIcon};

namespace draw::details {
struct {
  decltype(&BaseTheme::drawCoverPlaceholder) drawCoverPlaceholder = BaseTheme::drawCoverPlaceholder;
} GUI;
struct RenderConfig {
  int x, y, w, h;
};
struct ImageDecoderFactory {
  static ImageDecoderFactory* getDecoder(const std::string&) { std::abort(); }
  void decodeToFramebuffer(const std::string&, const GfxRenderer&, RenderConfig) { std::abort(); }
};
}  // namespace draw::details
#include "draw_cover.inc"

namespace draw {
extern "C" const uint8_t* const XP_HOME_ICONS[7] = {nullptr, nullptr, nullptr, nullptr, nullptr, nullptr, CoverIcon};
extern "C" void draw_home_art(XpUiRect, bool);

static void homeArt(XpUiRect box, bool black) {
  renderer.maskRoundedRectOutsideCorners(box.x, box.y, box.w, box.h, 18, Color::LightGray);
  const int x[]{box.x, box.x + box.w, box.x + box.w, box.x + box.w / 2, box.x};
  const int y[]{box.y, box.y, box.y + box.h, box.y + box.h - box.h / 3, box.y + box.h};
  renderer.fillPolygon(x, y, 5, black);
  renderer.drawIcon(CoverIcon, box.x + 3, box.y + 2, 32);
}

static void homePixels() {
  target = &renderer;
  uint64_t hash = 14695981039346656037ULL;
  for (int o = 0; o < 4; ++o) {
    renderer.setOrientation(static_cast<GfxRenderer::Orientation>(o));
    for (uint8_t bg : {0x69, 0x96}) {
      for (auto r : {XpUiRect{-4, 5, 39, 37}, XpUiRect{13, -7, 42, 41}, XpUiRect{16, 9, 36, 36}}) {
        renderer.setClipRect(3, 4, 53, 39);
        panel.pixels.fill(bg);
        homeArt(r, bg == 0x69);
        const auto parent = panel.pixels;
        panel.pixels.fill(bg);
        draw_home_art(r, bg == 0x69);
        assert(parent == panel.pixels);
        for (auto byte : panel.pixels) hash = (hash ^ byte) * 1099511628211ULL;
      }
    }
  }
  assert(hash == 0xae3ec3e29778d0ebULL);
}

static void primitives(int group, bool recording) {
  auto& r = renderer;
  r.setClipRect(0, 0, r.getScreenWidth(), r.getScreenHeight());
  if (group == 0) {
    r.fillRect(-5, -7, 22, 15, true);
    r.fillRect(4, 9, 0, 12, false);
    r.drawRoundedRect(5, 4, -1, 8, 1, 3, true);
    r.setClipRect(5, 3, 80, 55);
    auto old = r.getClipRect();
    r.setClipRect(11, 7, 16, 17);
    r.fillRect(-3, 0, 60, 60, false);
    r.setClipRect(old[0], old[1], old[2], old[3]);
    r.drawRect(0, 0, 56, 44, 2, true);
  } else if (group == 1) {
    // 13 bits per row. Non-white padding catches tightly packed or rounded-down strides.
    uint8_t mask[13 * 2];
    for (int i = 0; i < 26; ++i) mask[i] = uint8_t(0x35 + i * 37);
    r.drawIcon(mask, 17, 25, 13);
    r.drawIcon(mask, -4, 7, 13);
    memset(mask, 0xff, sizeof(mask));  // RAM must have been copied.
  } else if (group == 2) {
    r.setClipRect(6, 5, 112, 100);
    for (int i = 0; i < 4; ++i) {
      r.fillRectDither(-3 + i, 3 + i * 13, 54, 9, Color::LightGray);
      r.fillRectDither(58 + i, 7 + i * 13, 54, 11, Color::DarkGray);
    }
    r.maskRoundedRectOutsideCorners(4, 57, 42, 39, 13, Color::White);
  } else if (group == 3) {
    for (int i = 0; i < 16; ++i) {
      const int x = (i % 4) * 36 + 5, y = (i / 4) * 29 + 3;
      r.fillRoundedRect(x, y, 31, 23, 8, i & 1, i & 2, i & 4, i & 8, Color::LightGray);
      r.drawRoundedRect(x, y, 31, 23, 2, 8, i & 1, i & 2, i & 4, i & 8, true);
    }
  } else if (group == 4) {
    // The shared vertex produces equal intersections on the last scanline.
    const int tx[]{-4, 29, 14}, ty[]{4, 4, 25};
    const int rx[]{45, 63, 63, 54, 45}, ry[]{6, 6, 27, 18, 27};
    r.fillPolygon(tx, ty, 3);
    r.fillPolygon(rx, ry, 5, false);
  } else {
    for (XpUiRect box : {XpUiRect{3, 7, 35, 108}, XpUiRect{42, 7, 36, 107}, XpUiRect{82, 7, 36, 108},
                         XpUiRect{123, 7, 86, 159}, XpUiRect{1, 2, 0, 15}}) {
      if (recording)
        details::xp_native_details_placeholder(&box);
      else
        details::buffered(box);
    }
  }
}

static int geometry() {
  homePixels();
  uint64_t hash = 14695981039346656037ULL;
  for (int o = 0; o < 4; ++o)
    for (uint8_t bg : {0x69, 0x96}) {
      renderer.setOrientation(static_cast<GfxRenderer::Orientation>(o));
      for (int group = 0; group < 6; ++group) {
        panel.pixels.fill(bg);
        primitives(group, false);
        const auto expected = panel.pixels;
        for (auto byte : expected) hash = (hash ^ byte) * 1099511628211ULL;
        panel.pixels.fill(bg);
        auto* plan = xp_ui_plan_create(panel.profileWidth, panel.profileHeight, 24576);
        assert(plan);
        {
          GfxRenderer::RecordScope record(renderer, *plan);
          primitives(group, true);
        }
        assert(xp_ui_plan_ready(plan));
        assert(std::all_of(panel.pixels.begin(), panel.pixels.end(), [bg](auto b) { return b == bg; }));
        XpPageTarget target{};
        renderer.pageTarget(target, false);
        auto& band = target.glyphs;
        band.strip = 1;
        for (band.originY = 0; band.originY < band.height; band.originY += 17) {
          band.rows = std::min(17, band.height - band.originY);
          band.buffer = panel.pixels.data() + band.originY * band.stride;
          band.bufferLen = band.rows * band.stride;
          assert(xp_ui_plan_replay(plan, &band));
        }
        xp_ui_plan_drop(plan);
        if (expected != panel.pixels) {
          auto diff = std::mismatch(expected.begin(), expected.end(), panel.pixels.begin());
          fprintf(stderr, "group %d rotation %d offset %td direct %02x recorded %02x\n", group, o,
                  diff.first - expected.begin(), *diff.first, *diff.second);
          return 1;
        }
      }
    }
  auto* plan = xp_ui_plan_create(792, 528, 2048);
  assert(plan);
  const auto old = panel.pixels;
  {
    GfxRenderer::RecordScope record(renderer, *plan);
    for (int i = 0; i < 1000; ++i) renderer.drawPixel(i % 30, i / 30, i % 2);
  }
  XpPageTarget target{};
  renderer.pageTarget(target, false);
  assert(!xp_ui_plan_ready(plan) && !xp_ui_plan_replay(plan, &target.glyphs));
  xp_ui_plan_drop(plan);
  assert(panel.pixels == old && !renderer.recordingPlan());
  // J5D direct framebuffers including untouched bytes outside the X3 panel.
  assert(hash == 0xe0da7e6eb179b98fULL);
  return 0;
}
}  // namespace draw
