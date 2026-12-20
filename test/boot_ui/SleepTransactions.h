// The native activity and Rust artwork see the same files. The book and
// converter boundaries hand both sides the same decoded four-level rows.
#pragma once
#include <fstream>
#include <iomanip>
#include <utility>

#include "SleepCoverCache.h"

namespace transactions {
using std::cout;
using std::string;
constexpr int width = 96, height = 128;
string scenario;
std::vector<uint8_t> overlay;
struct HalDisplay {
  enum class GrayscaleMode { Direct, Absolute };
  bool usesBandPath() const { return true; }
} display;
struct Renderer {
  int getScreenWidth() const { return width; }
  int getScreenHeight() const { return height; }
  struct Caps {
    bool supported() const { return true; }
  };
  Caps grayscaleCapabilities(HalDisplay::GrayscaleMode) const { return {}; }
};
struct CrossPointSettings {
  enum SLEEP_SCREEN_COVER_FILTER { NO_FILTER } sleepScreenCoverFilter{};
  enum class SLEEP_SCREEN_COVER_MODE { FIT, CROP } sleepScreenCoverMode{};
} SETTINGS;
const char* panelGrayLevelsTag() { return "_lv004488ff"; }
bool cached;
struct File : ::HalFile {
  string path;
  ~File() {
    if (isOpen()) close();
  }
  bool isOpen() const { return !path.empty(); }
  size_t size() const { return 36918; }
  uint32_t modificationTime() const { return 17; }
  bool close() {
    cout << "close " << path << " ";
    path.clear();
    return true;
  }
};
using HalFile = File;
struct Card {
  bool openFileForRead(const char*, const string& path, File& file) {
    cout << "open " << path << " ";
    if (path == "/sleep-overlay.bmp") {
      if (scenario != "overlay" && scenario != "both") return false;
      file.bytes = overlay;
    } else if (path == "/sleep.bmp") {
      if (scenario != "custom" && scenario != "hit" && scenario != "write") return false;
    } else if (path.starts_with("/.crosspoint/sleep_")) {
      if (!cached) return false;
    } else if (path != "/cover.bmp" || scenario == "missing")
      return false;
    file.path = path;
    return true;
  }
  bool exists(const char* path) {
    cout << "exists " << path << " ";
    return cached && string(path).ends_with(".bmp");
  }
  bool openFileForWrite(const char*, const char* path, File& out) {
    cout << "create " << path << " ";
    if (scenario == "write") return false;
    out.path = path;
    return true;
  }
  bool rename(const char* from, const char* to) {
    cout << "rename " << from << " " << to << " ";
    return cached = true;
  }
  void remove(const char* path) { cout << "remove " << path << " "; }
} Storage;
struct Bitmap {
  File& file;
  Bitmap(File& f, bool = false, bool = false) : file(f) {}
  BmpReaderError parseHeaders() {
    cout << "parse ";
    return scenario == "broken" ? BmpReaderError::ShortRead : BmpReaderError::Ok;
  }
  bool hasNativePalette() const { return file.path != "/sleep.bmp"; }
  bool hasCompletePixelData() const { return true; }
  int getWidth() const { return width; }
  int getHeight() const { return height; }
  bool hasGreyscale() const { return true; }
  BmpReaderError rewindToData() const { std::abort(); }
};
struct BmpToBmpConverter {
  static bool bmpFileToBmpStream(File&, File&, bool, bool) {
    cout << "convert ";
    return true;
  }
};
struct DetachedRows {
  void reset() { cout << "reset "; }
};
struct SleepCover {
  const Bitmap& bitmap;
  string path;
  const Bitmap* gray = nullptr;
};
struct BookCoverInput {
  string path;
  DetachedRows* background;
};
struct FsHelpers {
  static bool hasPngExtension(const string& name) { return name.ends_with(".png"); }
};
enum class SleepRecentKind { Standard, Overlay };
void selectRandomSleepFile(const char* first, const char* second, SleepRecentKind, string&) {
  cout << "open " << first << " open " << second << " ";
}
void delay(int) { std::abort(); }
std::vector<uint8_t> levels;
bool decode(const char* name, bool composite) {
  File f;
  if (!Storage.openFileForRead("SLP", name, f)) return false;
  Bitmap bitmap(f);
  if (bitmap.parseHeaders() != BmpReaderError::Ok) return false;
  if (composite) cout << "seek0 ";
  for (int y = 0; y < height; ++y) {
    cout << "r" << y;
    if (scenario == "fault" && y == 3) return false;
    for (int x = 0; x < width; ++x) levels[(height - 1 - y) * width + x] = (x / 24 + y / 32) % 4;
  }
  return true;
}
bool showSleepBitmapBands(Renderer&, const Bitmap&, const char* path, bool, bool) { return decode(path, false); }
struct SleepActivity {
  Renderer renderer;
  struct Plan {
    bool overlay_cover;
  };
  struct Drawing {
    Plan plan;
    SleepCover* cover = nullptr;
  } state{};
  Drawing& drawing() { return state; }
  enum class BmpProbe { Invalid, Rendered, Refused, NeedsConversion };
  enum class BmpSource { Original, Cache };
  BmpProbe renderScreenReadyBmp(File&, const char*, bool&);
  BmpProbe renderBmpFile(File&, const char*, BmpSource, bool = false);
  bool renderCustomSleepBmp(const string&);
  bool renderBookCoverFile(const BookCoverInput&);
  bool renderSleepOverlayPath(const string&, DetachedRows*);
  void renderTransparentCustomSleepScreen(DetachedRows* = nullptr);
  void renderBitmapSleepScreen(const Bitmap&) { std::abort(); }
  void renderBlankSleepScreen() { cout << "blank "; }
  void renderDefaultSleepScreen() { cout << "default "; }
  bool renderTransparentOverlayPng(const string&, DetachedRows*) { std::abort(); }
  bool renderSleepOverlayFile(File& file, const char*, DetachedRows*) {
    OverlayBmpInfo info;
    if (!parseOverlayBmpHeader(file, info, false)) std::abort();
    std::vector<uint8_t> row(info.rowBytes);
    if (scanForUsefulAlpha(file, info, row.data()) != AlphaScanResult::Useful) std::abort();
    if (state.cover && !decode(state.cover->path.c_str(), true)) return false;
    return readTransparentOverlay(file, info, {}, ::GfxRenderer{width, height}, row.data(),
                                  [](int x, int y, uint8_t level) { levels[y * width + x] = level; });
  }
};
#define FREEINK_DRIVER_UC8253_X3 1
#define CONFIG_IDF_TARGET_ESP32C3 1
using GfxRenderer = Renderer;
#include "transactions.inc"
void run() {
  cout << std::hash<std::string_view>{}("/sleep.bmp|36918|17|96x128|f|t_lv004488ff") << "\n";
  std::ifstream image("overlay.bmp", std::ios::binary);
  overlay.assign(std::istreambuf_iterator<char>(image), {});
  for (auto name : {"custom", "hit", "write", "cover", "overlay", "both", "plain", "broken", "missing", "fault"}) {
    scenario = name;
    cached = scenario == "hit";
    levels.assign(width * height, 4);
    SleepActivity activity;
    DetachedRows bg;
    activity.state.plan.overlay_cover = scenario == "both" || scenario == "plain";
    cout << name << " ";
    bool ok;
    if (scenario == "custom" || scenario == "hit" || scenario == "write")
      ok = activity.renderCustomSleepBmp("/sleep.bmp");
    else if (scenario == "overlay")
      ok = activity.renderSleepOverlayPath("/sleep-overlay.bmp", &bg);
    else
      ok = activity.renderBookCoverFile({"/cover.bmp", &bg});
    cout << (ok ? "ok" : "err") << " ";
    if (ok)
      for (int mode = 0; mode <= 2; ++mode) {
        for (size_t first = 0; first < levels.size(); first += 8) {
          int byte = 0;
          for (size_t i = 0; i < 8; ++i) {
            int v = levels[first + i];
            bool white = v == 4 ? (0x5a & (128 >> i)) : v == 3 || (mode != 0 && v == mode);
            byte = byte * 2 + white;
          }
          cout << std::hex << std::setw(2) << std::setfill('0') << byte << std::dec;
        }
      }
    cout << "\n";
  }
}
}  // namespace transactions
