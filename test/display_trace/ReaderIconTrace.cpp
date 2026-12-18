#include <BoardConfig.h>
#include <FreeInkUIIcon.h>
#include <xp_ui.h>
#include <xp_ui_reader_chrome.h>

#include <algorithm>
#include <array>
#include <cassert>
#include <iostream>
#include <sstream>

#include "Trace.h"
#include "components/icons/cover.h"
#include "components/icons/listIcons.h"
#include "components/icons/readerToolbarIcons.h"
#include "src/driver/RustPanelDriver.cpp"

namespace ui = freeink::ui;
extern "C" void xp_test_icon(const XpReaderIcons*, const XpGlyphTarget*, XpUiPlan*, const uint8_t*, bool, uint32_t,
                             XpUiRect, XpUiRect, uint8_t);

extern "C" void xp_app_test_placeholder(const XpGlyphTarget*, XpUiRect, XpUiPlan*);

// BaseTheme::drawCoverPlaceholder uses a clockwise mask. A font scan skips only the fills.
static void placeholder(std::vector<uint8_t>& bytes, int w, int h, XpUiRect box, uint8_t orientation, bool candidate,
                        bool scan = false) {
  const int stride = w / 8;
  XpGlyphTarget target{bytes.data(),
                       static_cast<uint32_t>(bytes.size()),
                       w,
                       h,
                       stride,
                       0,
                       h,
                       {12, 16, 195, 320},
                       orientation,
                       0,
                       0,
                       0,
                       static_cast<uint8_t>(scan)};
  if (!candidate) {
    const int top = box.h / 3;
    for (int y = 0; y < box.h; ++y) {
      for (int x = 0; x < box.w; ++x) {
        const int lx = box.x + x, ly = box.y + y;
        if (lx < 12 || lx >= 195 || ly < 16 || ly >= 320) continue;
        const int row = 31 - (x - std::min(24, (box.w - 32) / 2)), col = y - std::min(24, (top - 32) / 2);
        const bool ink = box.w >= 36 && top >= 36 && row >= 0 && row < 32 && col >= 0 && col < 32 &&
                         !(CoverIcon[row * 4 + col / 8] & (128 >> (col % 8)));
        if (scan && !ink) continue;
        const int px = std::array{ly, w - 1 - lx, w - 1 - ly, lx}[orientation];
        const int py = std::array{h - 1 - lx, h - 1 - ly, lx, ly}[orientation];
        auto& b = bytes[py * stride + px / 8];
        if (ink || x == 0 || y == 0 || x == box.w - 1 || y >= top)
          b &= ~(128 >> (px % 8));
        else
          b |= 128 >> (px % 8);
      }
    }
    return;
  }
  auto direct = bytes, replay = bytes;
  xp_app_test_placeholder(&target, box, nullptr);
  auto* plan = xp_ui_plan_create(w, h, 24576);
  assert(plan);
  target.buffer = nullptr;
  target.strip = 1;
  target.scanning = 1;
  xp_app_test_placeholder(&target, box, plan);
  assert(xp_ui_plan_ready(plan));
  target.scanning = scan;
  for (int y = 0; y < h; y += 17) {
    target.originY = y;
    target.rows = std::min(17, h - y);
    target.bufferLen = target.rows * stride;
    target.buffer = direct.data() + y * stride;
    xp_app_test_placeholder(&target, box, nullptr);
    target.buffer = replay.data() + y * stride;
    target.scanning = 0;
    assert(xp_ui_plan_replay(plan, &target));
    target.scanning = scan;
  }
  xp_ui_plan_drop(plan);
  assert(bytes == direct);
  if (!scan) assert(bytes == replay);
}

// Compare the SDK's buffered sampling with both direct and recorded Rust bands.
static std::vector<uint8_t> frame(int w, int h, bool toolbar, bool selected, bool candidate, uint8_t orientation = 3) {
  enum class Group { List, Toolbar, Settings, Network };
  struct Mask {
    Group group;
    uint32_t id;
    ui::BitmapRef bitmap;
  };
  const Mask icons[] = {
      {Group::List, 0, ui::bitmapFromIcon(icon_bookmark_32)},
      {Group::List, 1, ui::bitmapFromIcon(icon_trash_2_24)},
      {Group::List, 3, ui::lucideDeleteIcon28()},
      {Group::Toolbar, XP_UI_READER_TOOL_CONTENTS, ui::bitmapFromIcon(icon_reader_contents_24)},
      {Group::Toolbar, XP_UI_READER_TOOL_TEXT, ui::bitmapFromIcon(icon_reader_text_24)},
      {Group::Toolbar, XP_UI_READER_TOOL_MORE, ui::bitmapFromIcon(icon_reader_more_24)},
      {Group::Toolbar, XP_UI_READER_TOOL_PREV, ui::bitmapFromIcon(icon_reader_back_24)},
      {Group::Toolbar, XP_UI_READER_TOOL_NEXT, ui::bitmapFromIcon(icon_reader_next_24)},
      {Group::Settings, 1, ui::bitmapFromIcon(icon_settings_32)},
      {Group::Settings, 2, ui::bitmapFromIcon(icon_smartphone_32)},
      {Group::Settings, 3, ui::bitmapFromIcon(icon_book_open_32)},
      {Group::Settings, 4, ui::bitmapFromIcon(icon_pointer_32)},
      {Group::Settings, 5, ui::bitmapFromIcon(icon_library_32)},
      {Group::Settings, 6, ui::bitmapFromIcon(icon_wifi_32)},
      {Group::Settings, 7, {}},
      {Group::Network, 0, ui::bitmapFromIcon(icon_wifi_32)},
      {Group::Network, 1, ui::bitmapFromIcon(icon_library_32)},
      {Group::Network, 2, ui::bitmapFromIcon(icon_radio_tower_32)},
      {Group::Network, 3, ui::bitmapFromIcon(icon_book_32)},
      {Group::Network, 4, ui::bitmapFromIcon(icon_usb_32)},
  };
  std::vector<uint8_t> bytes(w / 8 * h, selected && !toolbar ? 0 : 255);
  // Keep adjacent SPI rows distinct so the trace cannot collapse them.
  for (int y = 0; y < h; ++y) bytes[y * (w / 8)] = static_cast<uint8_t>(y);
  int x = 11;
  for (const auto& [group, id, bitmap] : icons) {
    if (toolbar != (group == Group::Toolbar)) continue;
    const bool settings = group == Group::Settings;
    const auto* network = group == Group::Network ? bitmap.data : nullptr;
    const XpUiRect box{static_cast<int16_t>(network ? 11 + 46 * id : x), static_cast<int16_t>(network ? 336 : 13), 37,
                       31};
    x += 46;
    const XpUiRect clip =
        selected ? XpUiRect{static_cast<int16_t>(box.x + 10), static_cast<int16_t>(box.y + 8), 17, 16} : box;
    if (!candidate) {
      if (!bitmap) continue;
      ui::forEachBitmapPixel({box.x, box.y, box.w, box.h}, bitmap,
                             toolbar ? ui::BitmapMode::Center : ui::BitmapMode::Contain, [&](int x, int y) {
                               if (x < clip.x || y < clip.y || x >= clip.x + clip.w || y >= clip.y + clip.h) return;
                               const auto px = std::array{y, w - 1 - x, w - 1 - y, x}[orientation];
                               const auto py = std::array{h - 1 - x, h - 1 - y, x, y}[orientation];
                               auto& byte = bytes[py * (w / 8) + px / 8];
                               if (selected && !toolbar)
                                 byte |= 128 >> (px % 8);
                               else
                                 byte &= ~(128 >> (px % 8));
                             });
      continue;
    }
    auto direct = bytes;
    auto buffered = bytes;
    XpGlyphTarget full{buffered.data(),
                       static_cast<uint32_t>(buffered.size()),
                       w,
                       h,
                       w / 8,
                       0,
                       h,
                       {1, 2, 3, 4},
                       orientation,
                       0,
                       0,
                       0,
                       0};
    xp_test_icon(&XP_READER_ICONS, &full, nullptr, network, settings, id, box, clip, selected);
    assert(full.clip.left == 1 && full.clip.top == 2 && full.clip.right == 3 && full.clip.bottom == 4);
    auto* plan = xp_ui_plan_create(w, h, 24576);
    assert(plan);
    XpGlyphTarget target{nullptr, 0, w, h, w / 8, 0, 0, {0, 0, w, h}, orientation, 0, 0, 1, 0};
    xp_test_icon(&XP_READER_ICONS, &target, plan, network, settings, id, box, clip, selected);
    assert(xp_ui_plan_ready(plan));
    for (int y = 0; y < h; y += 9) {
      target.originY = y;
      target.rows = std::min(9, h - y);
      target.bufferLen = target.rows * w / 8;
      target.buffer = direct.data() + y * w / 8;
      xp_test_icon(&XP_READER_ICONS, &target, nullptr, network, settings, id, box, clip, selected);
      target.buffer = bytes.data() + y * w / 8;
      assert(xp_ui_plan_replay(plan, &target));
    }
    xp_ui_plan_drop(plan);
    assert(bytes == direct && bytes == buffered);
  }
  placeholder(bytes, w, h, {19, 57, 134, 259}, orientation, candidate);
  return bytes;
}

static std::string capture(uint32_t controller, bool candidate) {
  const bool x3 = controller == XP_DISPLAY_UC8253_X3 || controller == XP_DISPLAY_UC8279_X3;
  BoardConfig::ACTIVE = x3 ? BoardConfig::XTEINK_X3 : BoardConfig::XTEINK_X4;
  if (controller == XP_DISPLAY_UC8279_X3) BoardConfig::ACTIVE = BoardConfig::XTEINK_X3_UC8279;
  if (controller == XP_DISPLAY_UC8279_X4) BoardConfig::ACTIVE.displayControllerVariant = 0x67;
  const auto& board = BoardConfig::ACTIVE;
  const auto& pins = board.display;
  alignas(XP_DISPLAY_STATE_ALIGN) std::array<uint8_t, XP_DISPLAY_STATE_BYTES> state{};
  freeink::RustPanelDriver panel(controller, state.data(), state.size(), 0, nullptr, 0);
  freeink::EpdBus bus;
  trace::configure(true, static_cast<int>(panel.busyPolarity()), {});
  bus.begin({pins.sclk, pins.mosi, pins.cs, pins.dc, pins.rst, pins.busy, pins.powerEnable}, panel.spiHz(),
            panel.busyPolarity());
  trace::finish();
  std::ostringstream output;
  auto* previous = std::cout.rdbuf(output.rdbuf());
  panel.begin(bus);
  const auto w = board.displayWidth, h = board.displayHeight;
  for (bool toolbar : {false, true}) {
    trace::step(toolbar ? "toolbar" : "list");
    for (bool selected : {false, true}) {
      auto pixels = frame(w, h, toolbar, selected, candidate);
      assert(pixels == frame(w, h, toolbar, selected, false));
      auto mode = selected ? freeink::RefreshMode::Fast : freeink::RefreshMode::Full;
#ifndef READER_ICON_X4_RESIDENT
      if (!x3) {
        panel.display(bus, pixels.data(), nullptr, mode, false);
        continue;
      }
#endif
      freeink::BusContext context{&bus, {}};
      auto table = freeink::busTable(context);
      std::array<uint8_t, 8000> scratch;
      XpDisplaySource source{sizeof(source),
                             pixels.data(),
                             scratch.data(),
                             scratch.size(),
                             80,
                             w,
                             [](void* data, uint8_t* out, uint16_t y, uint16_t rows) -> uint32_t {
                               const int stride = BoardConfig::ACTIVE.displayWidth / 8;
                               std::copy_n(static_cast<uint8_t*>(data) + y * stride, rows * stride, out);
                               return XP_DISPLAY_OK;
                             }};
      XpDisplayRequest request{};
      request.struct_size = sizeof(request);
      request.flags = XP_DISPLAY_FLAG_RESIDENT_SOURCE;
      request.data_len = pixels.size();
      request.mode = static_cast<uint32_t>(mode);
      const bool split = toolbar && x3;
      request.operation = split ? XP_DISPLAY_OP_DISPLAY_START : XP_DISPLAY_OP_DISPLAY;
      assert(xp_display_execute_source(state.data(), &table, &request, &source, nullptr) == XP_DISPLAY_OK);
      if (split) {
        request.operation = XP_DISPLAY_OP_DISPLAY_FINISH;
        assert(xp_display_execute_source(state.data(), &table, &request, &source, nullptr) == XP_DISPLAY_OK);
      }
    }
  }
  trace::finish();
  std::cout.rdbuf(previous);
  return output.str();
}

void checkHomeThumbnail();

int main() {
  checkHomeThumbnail();
  auto* probe = xp_ui_plan_create(792, 528, 24576);
  assert(probe);
  auto* full = xp_ui_plan_create(792, 528, xp_ui_plan_bytes(probe));
  xp_ui_plan_drop(probe);
  assert(full);
  XpGlyphTarget target{nullptr, 0, 792, 528, 99, 0, 0, {0, 0, 792, 528}, 3, 0, 0, 1, 0};
  xp_app_test_placeholder(&target, {12, 16, 70, 120}, full);
  assert(!xp_ui_plan_ready(full));
  xp_ui_plan_drop(full);

  for (uint8_t orientation = 0; orientation < 4; ++orientation) {
    for (auto box : std::array<XpUiRect, 7>{{{10, 12, 0, 120},
                                             {12, 16, 1, 1},
                                             {17, 20, 35, 108},
                                             {18, 20, 36, 107},
                                             {9, 10, 36, 108},
                                             {19, 31, 53, 159},
                                             {-24, -23, 230, 365}}}) {
      for (bool scan : {false, true}) {
        auto expected = std::vector<uint8_t>(792 * 528 / 8, 0x55);
        auto actual = expected;
        placeholder(expected, 792, 528, box, orientation, false, scan);
        placeholder(actual, 792, 528, box, orientation, true, scan);
        assert(expected == actual);
      }
    }
    for (bool toolbar : {false, true}) {
      for (bool selected : {false, true}) {
        assert(frame(792, 528, toolbar, selected, true, orientation) ==
               frame(792, 528, toolbar, selected, false, orientation));
      }
    }
  }
  for (auto controller : std::array<uint32_t, 5>{XP_DISPLAY_UC8253_X3, XP_DISPLAY_UC8279_X3, XP_DISPLAY_SSD1677,
                                                 XP_DISPLAY_UC8179, XP_DISPLAY_UC8279_X4}) {
    auto expected = capture(controller, false);
    std::cerr << "controller " << controller << " trace bytes " << expected.size() << "\n";
    assert(expected.size() > 100000);
    auto actual = capture(controller, true);
    if (actual != expected) {
      auto n = std::mismatch(actual.begin(), actual.end(), expected.begin(), expected.end()).first - actual.begin();
      std::cerr << "controller " << controller << " offset " << n << "\n"
                << actual.substr(n, 110) << "\nexpected " << expected.substr(n, 110) << "\n";
      return 1;
    }
  }
}
