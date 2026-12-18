#include <algorithm>
#include <array>
#include <cassert>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <map>
#include <string>
#include <string_view>
#include <vector>

#include "PanelCapture.h"
#include "ResourceCallbacks.h"
#include "legacy_render_wire.h"
#include "xp_app.h"
#include "xp_epub_session.h"
#include "xp_ffi.h"
#include "xp_hal.h"
#include "xp_page_paint.h"

extern "C" void xp_epub_test_while_font_pinned(const XpLoadedFonts*, void*, void (*)(void*));
extern "C" void xp_test_fail_allocation_after(size_t count);
extern "C" size_t xp_test_allocation_attempts();
extern "C" size_t xp_test_live_allocations();

namespace {
constexpr unsigned stride = 99, height = 528;
std::array<uint8_t, stride * height> frame;
PanelCapture* capture;
XpLoadedFonts fonts;
const void* fontAddress = &fonts;
uint32_t generation = 0;
std::vector<size_t> requests;
std::vector<std::string> reasons;
unsigned rejectAt, allocations, refusals, installs, accepted;
size_t framesAtInstall;
unsigned detaches, publications;

bool imagePage, sequencedImage, placeholderShown;
XpHalBattery gauge{};
XpHalClock clockState{};
unsigned gaugeReads, clockReads;

unsigned imageWidth, imageHeight;
std::vector<uint8_t> cacheFile;
size_t failImageAllocation = SIZE_MAX, imageAllocations;

bool compareWaveforms, textAA = true, coldPanel;
unsigned counter = 3, residentOperations;
unsigned scanSamples, visibleSamples, clocks, batteries, notes;
unsigned plane, row, rows;
uint8_t* band;
bool scanning, rejectedSource, changedBeforePin, rejectMirror, rejectFirstBand;
std::array<uint8_t, 4> statusBytes;
uint32_t tick() { return scanning ? 1000 : (placeholderShown ? 22000 : 11000); }
void readSensors() {
  const XpHalBatteryServices power{nullptr, tick,
                                   [](void*, uint16_t* out) {
                                     ++gaugeReads;
                                     *out = placeholderShown ? 80 : 79;
                                     return true;
                                   },
                                   nullptr};
  const XpHalClockServices rtc{nullptr,
                               [](void*, XpHalCalendar* out) {
                                 ++clockReads;
                                 *out = {1970, 1, 1, static_cast<uint8_t>(placeholderShown ? 10 : 9), 0, 0};
                                 return true;
                               },
                               tick};
  const auto percent = xp_hal_power_battery(&gauge, &power, true);
  int64_t utc;
  assert(xp_hal_clock_read(&clockState, &rtc, &utc));
  statusBytes = {static_cast<uint8_t>(percent), static_cast<uint8_t>(utc / 3600), 0x55, 0x4b};
}
std::map<uint8_t*, size_t> live;
uint8_t* allocate(uint8_t domain, size_t bytes) {
  assert(domain == XP_APP_MEMORY_DEFAULT);
  requests.push_back(bytes);
  if (++allocations == rejectAt) {
    ++refusals;
    return nullptr;
  }
  auto* p = static_cast<uint8_t*>(std::malloc(bytes));
  assert(p && live.emplace(p, bytes).second);
  return p;
}
void release(uint8_t domain, uint8_t* p) {
  assert(domain == XP_APP_MEMORY_DEFAULT && live.erase(p) == 1);
  std::free(p);
}
uint32_t query(void*, uint8_t kind) {
  switch (kind) {
    case XP_EPUB_RENDER_IS_X3:
    case XP_EPUB_RENDER_IS_UC8253:
      return 1;
    case XP_EPUB_RENDER_OVERLAY_CAPS:
      return 3;
    case XP_EPUB_RENDER_WIDTH_BYTES:
      return stride;
    case XP_EPUB_RENDER_HEIGHT:
      return height;
    case XP_EPUB_RENDER_MAX_BLOCK:
    case XP_EPUB_RENDER_FREE_HEAP:
      return 180000;
    case XP_EPUB_RENDER_WIDTH:
      return stride * 8;
    case XP_EPUB_RENDER_MODE:
      return plane;
    case XP_EPUB_RENDER_IS_BW:
      return !plane;
    default:
      return 0;
  }
}
uint32_t operation(void*, const XpEpubPhysicalOp* op) {
  switch (op->kind) {
    case XP_EPUB_RENDER_MODE_SET:
      plane = op->mode;
      break;
    case XP_EPUB_RENDER_STRIP_BEGIN:
      band = op->buffer;
      row = op->y;
      rows = op->rows;
      break;
    case XP_EPUB_RENDER_STRIP_END:
      band = nullptr;
      break;
    case XP_EPUB_RENDER_CLEAR:
      std::fill_n(band ? band : frame.data(), band ? rows * stride : frame.size(), op->value);
      break;
    case XP_EPUB_RENDER_DISPLAY:
      capture->operation(XP_DISPLAY_OP_DISPLAY, frame.data(), frame.size(), op->mode == XP_UI_HALF ? 1 : 2);
      if (sequencedImage && !placeholderShown) {
        assert(gaugeReads == 2 && clockReads == 2 && statusBytes[0] == 79 && statusBytes[1] == 9);
        placeholderShown = true;
      }
      break;
    case XP_EPUB_RENDER_PRECONDITION:
      capture->operation(XP_DISPLAY_OP_GRAY_PRECONDITION, nullptr, 0);
      break;
    case XP_EPUB_RENDER_GRAY_BASE:
      capture->operation(XP_DISPLAY_OP_GRAY_BASE, frame.data(), frame.size(), op->mode == XP_UI_HALF ? 1 : 2);
      break;
    case XP_EPUB_RENDER_CLEANUP:
      capture->operation(XP_DISPLAY_OP_GRAY_CLEANUP, frame.data(), frame.size());
      break;
    case XP_EPUB_RENDER_WRITE_PLANE:
      capture->operation(XP_DISPLAY_OP_GRAY_STRIP, op->buffer, op->rows * stride, op->mode == 1 ? 0 : 1, op->y,
                         op->rows);
      break;
    case XP_EPUB_RENDER_WAIT:
      capture->operation(XP_DISPLAY_OP_DISPLAY_FINISH, frame.data(), frame.size());
      break;
    case XP_EPUB_RENDER_GRAY_DISPLAY:
      capture->operation(XP_DISPLAY_OP_GRAY_DISPLAY, frame.data(), frame.size());
      break;
  }
  return 1;
}
void command(void*, uint8_t cmd, uint32_t reuse) {
  const bool outline = cmd == XP_UI_READER_RENDER_PLACEHOLDERS;
  if (imagePage && !scanning && (cmd == XP_UI_READER_RENDER_PAGE || cmd == XP_UI_READER_RENDER_IMAGES || outline)) {
    // Independent portrait reference for the fixture at logical (7,11).
    for (unsigned y = 0; y < imageHeight; ++y) {
      for (unsigned x = 0; x < imageWidth; ++x) {
        const unsigned px = y + 11, py = 527 - (x + 7);
        if (band && (py < row || py >= row + rows)) continue;
        const unsigned level = (cacheFile[4 + y * ((imageWidth + 3) / 4) + x / 4] >> (6 - 2 * (x % 4))) & 3;
        auto& dst = (band ? band : frame.data())[(py - (band ? row : 0)) * stride + px / 8];
        const uint8_t bit = 0x80 >> (px % 8);
        if (outline) {
          if (x == 0 || y == 0 || x + 1 == imageWidth || y + 1 == imageHeight)
            dst &= ~bit;
          else
            dst |= bit;
          continue;
        }
        if (!plane && level < 3) dst &= ~bit;
        if (plane && (level == 1 || (plane == 2 && level == 2))) dst |= bit;
      }
    }
  }
  if (cmd != XP_UI_READER_RENDER_STATUS) return;
  if (reuse == 5) {
    assert(live.empty());  // Title lookup precedes scratch, plan and mask reservations.
    return;
  }
  if (reuse == 4) {
    ++publications;
    return;
  }
  if (reuse == 2) {
    if (!scanning) ++generation;  // A footer font lookup may change the generation.
    return;
  }
  if (scanning) {
    ++scanSamples;
  } else {
    ++visibleSamples;
  }
  statusBytes = {static_cast<uint8_t>(10 + ++clocks), static_cast<uint8_t>(90 - ++batteries),
                 static_cast<uint8_t>(++notes % 3), 0x4b};
  readSensors();
  if (!scanning && reuse == 0) {
    ++publications;
    if (sequencedImage) {
      for (unsigned x = 0; x < statusBytes.size() * 8; ++x) {
        if (!(statusBytes[x / 8] & (0x80 >> (x % 8)))) frame[(527 - x) * stride + 768 / 8] &= 0x7f;
      }
    }
    if (!compareWaveforms) std::copy(statusBytes.begin(), statusBytes.end(), frame.begin());
  }
}
uint32_t fact(void*, uint8_t kind) {
  if (kind == XP_UI_READER_RENDER_IMAGES_NEED_DECODE) return sequencedImage && !placeholderShown;
  if (kind == XP_UI_READER_RENDER_HAS_IMAGES) return imagePage;
  if (kind == XP_UI_READER_RENDER_TEXT_AA) return textAA;
  if (kind == XP_UI_READER_RENDER_COUNTER) return counter;
  if (kind == XP_UI_READER_RENDER_FREQUENCY) return 3;
  return 0;
}
ResourceCallbacks callbacks{nullptr,
                            query,
                            operation,
                            [](void*, XpEpubFontScan*) -> uint8_t {
                              scanning = true;
                              return 1;
                            },
                            [](void*, XpEpubFontScan*) { scanning = false; },
                            [](void*, XpEpubFontScan*) {},
                            [](void*, uint8_t*, uint32_t) {},
                            [](void*, void* source) -> uint8_t {
                              if (source) {
                                ++installs;
                                if (rejectedSource) {
                                  ++refusals;
                                  return 0;
                                }
                                ++accepted;
                                capture->resident = static_cast<XpDisplaySource*>(source);
                                framesAtInstall = capture->trace.size();
                                if (changedBeforePin) ++generation;
                              } else {
                                ++detaches;
                                capture->resident = nullptr;
                                if (changedBeforePin) assert(capture->trace.size() == framesAtInstall);
                              }
                              return 1;
                            },
                            [](void*, size_t* n) {
                              assert(!rejectMirror);
                              *n = frame.size();
                              return frame.data();
                            },
                            fact,
                            command,
                            [](void*, uint8_t severity, const uint8_t* bytes, size_t len) {
                              std::string_view message(reinterpret_cast<const char*>(bytes), len);
                              if (message.substr(0, 14) == "Band refusal: ") {
                                assert(severity == 0 && visibleSamples == 0 && publications == 0);
                                assert(gaugeReads == 1 && clockReads == 1);
                                assert(gauge.battery_poll_ms == 1000 && clockState.last_poll_ms == 1000);
                                reasons.emplace_back(message.substr(14));
                              }
                            }};
}  // namespace
extern "C" uint8_t xp_native_render_target(XpPageTarget* out) {
  *out = {};
  out->fonts = &fonts;
  if (rejectFirstBand && band) {
    rejectFirstBand = false;
    ++generation;
  }
  out->glyphs = {band ? band : frame.data(),
                 static_cast<uint32_t>(band ? rows * stride : frame.size()),
                 792,
                 528,
                 99,
                 band ? static_cast<int>(row) : 0,
                 band ? static_cast<int>(rows) : 528,
                 {0, 0, 792, 528},
                 0,
                 static_cast<uint8_t>(plane),
                 0,
                 static_cast<uint8_t>(band != nullptr),
                 static_cast<uint8_t>(scanning)};
  return 1;
}
extern "C" size_t xp_native_page_image_file(XpPageImageFile* file, XpPageImageFileOp op, const uint8_t* path,
                                            uint8_t* bytes, size_t length) {
  assert(imagePage && !capture->resident);
  auto& pos = file->words[0];
  switch (op) {
    case XP_IMAGE_FILE_INIT:
      pos = 0;
      return 0;
    case XP_IMAGE_FILE_CLOSE:
    case XP_IMAGE_FILE_DROP:
      return 0;
    case XP_IMAGE_FILE_OPEN:
      return (!sequencedImage || placeholderShown) && !std::strcmp(reinterpret_cast<const char*>(path), "image.px2");
    case XP_IMAGE_FILE_SIZE:
      return cacheFile.size();
    case XP_IMAGE_FILE_READ:
      assert(pos <= cacheFile.size() && length <= cacheFile.size() - pos);
      std::copy_n(cacheFile.begin() + pos, length, bytes);
      pos += length;
      return length;
    default:
      std::abort();
  }
}
int main(int argc, char** argv) {
  const bool fullImage = argc == 2 && std::string_view(argv[1]) == "--full-image";
  sequencedImage = argc == 2 && std::string_view(argv[1]) == "--sequenced-image";
  imagePage = sequencedImage || fullImage || (argc == 2 && std::string_view(argv[1]) == "--image");
  imageWidth = fullImage ? 496 : 96;
  imageHeight = fullImage ? 744 : 128;
  cacheFile.resize(4 + ((imageWidth + 3) / 4) * imageHeight);
  cacheFile[0] = imageWidth & 255;
  cacheFile[1] = imageWidth >> 8;
  cacheFile[2] = imageHeight & 255;
  cacheFile[3] = imageHeight >> 8;
  for (size_t i = 4; i < cacheFile.size(); ++i) cacheFile[i] = (i * 71) ^ (i >> 6);
  xp_font_registry_init(&fonts, &generation, nullptr);
  static XpAppResources resources{};
  resources.font_owner = &fontAddress;
  resources.buffer_allocate = allocate;
  resources.buffer_release = release;
  // Encoded empty page. Advancing status inputs provide different visible pixels on each call.
  std::vector<uint8_t> wire(6, 0);
  if (imagePage) {
    wire = {1,
            0,
            2,
            0,
            0,
            0,
            0,
            9,
            0,
            0,
            0,
            'i',
            'm',
            'a',
            'g',
            'e',
            '.',
            'j',
            'p',
            'g',
            0,
            0,
            0,
            0,
            cacheFile[0],
            cacheFile[1],
            cacheFile[2],
            cacheFile[3],
            0,
            0,
            0,
            0};
  }
  XpPageInfo info{};
  assert(xp_page_arena_size(wire.data(), wire.size(), &info) == 0);
  std::vector<uint8_t> arena(info.arena_size);
  assert(xp_page_decode(wire.data(), wire.size(), 37, arena.data(), arena.size(), &info) == 0);
  auto run = [&](bool resident, unsigned refuse, bool source) {
    assert(live.empty());
    requests.clear();
    reasons.clear();
    rejectAt = refuse;
    rejectedSource = source;
    allocations = refusals = installs = accepted = scanSamples = visibleSamples = clocks = batteries = notes = plane =
        row = rows = 0;
    detaches = publications = 0;
    gauge = {};
    clockState = {0, 0, true, false};
    gaugeReads = clockReads = 0;
    placeholderShown = false;
    PanelCapture panel;
    capture = &panel;
    if (compareWaveforms) {
      // Establish the previous red plane, then select either a warm or forced-resync turn.
      panel.operation(XP_DISPLAY_OP_DISPLAY, frame.data(), frame.size(), 2);
      if (coldPanel) panel.operation(XP_DISPLAY_OP_RESYNC, nullptr, 0, 0, 0, 0, 1);
      panel.trace.clear();
    }
    band = nullptr;
    scanning = false;
    frame.fill(255);
    auto* owner = xp_epub_test_render_resources_create();
    const size_t initial = xp_test_live_allocations();
    xp_test_fail_allocation_after(failImageAllocation);
    xp_epub_test_render_resources_run(owner, &callbacks, &resources, arena.data(), arena.size(), resident, 768);
    imageAllocations = xp_test_allocation_attempts();
    xp_test_fail_allocation_after(SIZE_MAX);
    assert(xp_test_live_allocations() == initial);
    xp_epub_test_render_resources_destroy(owner);
    residentOperations = panel.residentOperations;
    assert(live.empty());
    const bool presented = !panel.trace.empty();
    if (presented) assert(panel.trace.size() > (textAA ? 50u : 10u));
    printf(
        "resident=%u refusal=%u source=%u allocations=%u refused=%u installs=%u accepted=%u scan=%u visible=%u "
        "cs_frames=%zu\n",
        resident, refuse, source, allocations, refusals, installs, accepted, scanSamples, visibleSamples,
        panel.trace.size());
    fflush(stdout);
    // Prewarm samples once. Only one subsequent status may supply visible pixels.
    assert(scanSamples == 1 && publications == (presented ? (sequencedImage ? 2u : 1u) : 0u));
    const unsigned samples = 1 + visibleSamples;
    assert(clocks == samples && batteries == samples && notes == samples);
    assert(statusBytes.back() == 0x4b);
    return panel.trace;
  };
  if (sequencedImage) {
    compareWaveforms = true;
    callbacks.paintFooter = [](void*, void* raw) {
      if (scanning) return;
      auto& t = static_cast<XpPageTarget*>(raw)->glyphs;
      assert(t.originY == 768 && t.orientation == 3);
      std::copy(statusBytes.begin(), statusBytes.end(), t.buffer);
    };
    const auto reference = run(false, 0, false);
    assert(gaugeReads == 3 && clockReads == 3 && gauge.battery_poll_ms == 22000 && clockState.last_poll_ms == 22000);
    assert(run(true, 0, false) == reference);
    assert(installs == 2 && accepted == 2 && detaches == 2 && reasons.empty());
    assert(gaugeReads == 3 && clockReads == 3 && gauge.battery_poll_ms == 22000 && clockState.last_poll_ms == 22000);
    assert(statusBytes[0] == 80 && statusBytes[1] == 10);
    return 0;
  }
  if (imagePage) {
    compareWaveforms = true;
    for (bool aa : {false, true}) {
      textAA = aa;
      const auto reference = run(false, 0, false);
      assert(run(true, 0, false) == reference);
      assert(accepted == 1 && detaches == 1 && residentOperations && reasons.empty());
      const auto allocations = imageAllocations;
      assert(allocations == (fullImage ? 17u : 6u));  // Page lists, packed rows, descriptors, path and presentation.
      // Persistent failure also denies the text-only turn allocation.
      for (size_t index = 0; index < allocations; ++index) {
        failImageAllocation = index;
        assert(run(true, 0, false).empty());
        assert(accepted == 0 && reasons == std::vector<std::string>(1, "image-allocation"));
      }
      failImageAllocation = SIZE_MAX;
      assert(run(true, 0, true).empty());
      assert(accepted == 0 && reasons == std::vector<std::string>(1, "source-install"));
    }
    return 0;
  }
  compareWaveforms = true;
  const auto golden = run(false, 0, false);
  for (unsigned fail : {1u, 2u, 3u}) {
    auto result = run(true, fail, false);
    assert(refusals == 1 && installs == 1 && accepted == 1 && visibleSamples == 1 && result == golden);
    assert(reasons.empty());  // A successful retry does not report a refusal.
    assert(requests.at(0) == 7920);
    if (fail > 1) assert(requests.at(1) == 3 * 528 + 24 * 66);
    if (fail == 3) assert(requests.at(2) > 12000 && requests.at(2) < 13000);
  }
  rejectMirror = true;
  assert(run(true, 0, false) == golden && reasons.empty());
  rejectMirror = false;
  rejectFirstBand = true;
  assert(run(true, 0, false) == golden && reasons.empty());
  auto runPinned = [&] {
    assert(run(true, 0, false).empty() && reasons == std::vector<std::string>(1, "font-writer"));
  };
  xp_epub_test_while_font_pinned(&fonts, &runPinned, [](void* p) { (*static_cast<decltype(runPinned)*>(p))(); });
  auto result = run(true, 0, true);
  assert(refusals == 2 && installs == 2 && !accepted && visibleSamples == 0 && result.empty());
  assert(reasons == std::vector<std::string>(1, "source-install"));
  run(true, 0, false);
  assert(reasons.empty());
  assert(!refusals && accepted == 1 && detaches == 1 && visibleSamples == 1);
  changedBeforePin = true;
  assert(run(true, 0, false).empty() && accepted == 2 && detaches == 2 && visibleSamples == 0);
  assert(reasons == std::vector<std::string>(1, "font-generation"));
  changedBeforePin = false;
  compareWaveforms = true;
  for (bool cold : {false, true}) {
    for (bool aa : {false, true}) {
      for (unsigned due : {1u, 3u}) {
        coldPanel = cold;
        textAA = aa;
        counter = due;
        const auto buffered = run(false, 0, false);
        assert(!accepted && !residentOperations);
        assert(run(true, 0, false) == buffered);
        assert(accepted == 1 && detaches == 1 && residentOperations && reasons.empty());
        assert(run(true, 0, true).empty());
        assert(!accepted && !residentOperations && reasons == std::vector<std::string>(1, "source-install"));
      }
    }
  }
}
