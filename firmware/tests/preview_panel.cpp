// Run the actual firmware guest with a recording board_panel callback.
// Test-only SDK headers and allocator bindings come from test/display_trace.
#include <BoardConfig.h>

#include <algorithm>
#include <cassert>
#include <cstdio>
#include <cstring>
#include <utility>

static uint16_t selection;
extern "C" uint16_t board_display_id() { return selection; }
extern "C" uint32_t board_vcom(uint32_t op, uint32_t) {
  assert(op == 0);
  return BoardConfig::isEegoA4() ? 0x32 : 0x14;
}
static uint32_t now;
static uint32_t board_millis() { return now; }
static void board_delay(uint32_t dt) { now += dt; }
static constexpr unsigned MALLOC_CAP_SPIRAM = 1, MALLOC_CAP_INTERNAL = 2, MALLOC_CAP_8BIT = 4;
static void* heap_caps_malloc(size_t n, unsigned) { return malloc(n); }
static void heap_caps_free(void* p) { free(p); }
extern "C" void board_write(const void*, size_t) {}
#define LOG_ERR(...) std::abort()
#define LOG_DBG(...) ((void)0)
#include "Panel.cpp"

static_assert(HalDisplay::DISPLAY_WIDTH == BoardConfig::DEFAULT_DEVICE.displayWidth);
static_assert(HalDisplay::DISPLAY_HEIGHT == BoardConfig::DEFAULT_DEVICE.displayHeight);

extern "C" uint32_t board_panel(uint32_t op, const uint8_t* data, size_t n, uint32_t arg) {
  static bool selected;
  const auto& board = BoardConfig::ACTIVE;
  switch (op) {
    case 0:
      assert(!selected);
      selected = true;
      puts("spi.txn.begin");
      break;
    case 1:
      assert(selected);
      selected = false;
      puts("spi.txn.end");
      break;
    case 2:
    case 3:
      assert(selected && n);
      printf("pin.write %d %d\nspi.bytes n=%zu hex=", board.display.dc, op == 3, n);
      for (size_t i = 0; i < n; ++i) printf("%02x", data[i]);
      puts("");
      break;
    case 5:
      printf("reset %u\n", unsigned(arg));
      break;
    case 6:
      return 1;
    case 7:
    case 8:
      printf("wait %u %u\n", op, unsigned(arg & 255));
      break;
    case 9:
      now += arg / 1000;
      break;
    default:
      std::abort();
  }
  return 1;
}

int main(int argc, char** argv) {
  assert(argc == 2);
  selection = std::strtoul(argv[1], nullptr, 0);
  puts("step begin");
  display.begin(false);
  puts("step clear 255");
  display.clearScreen(255);
  puts("step display 0");
  display.displayBuffer(HalDisplay::FULL_REFRESH, false);
  puts("step clear 0");
  display.clearScreen(0);
  puts("step display 2");
  display.displayBuffer(HalDisplay::FAST_REFRESH, false);
  puts("step sleep");
  display.deepSleep();
}
