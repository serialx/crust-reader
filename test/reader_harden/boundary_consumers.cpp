#include "util/ScreenshotInfo.h"
namespace FsHelpers {
static void sanitizePathComponentForFat32(const char* in, char* out, size_t size) { snprintf(out, size, "%s", in); }
}  // namespace FsHelpers
struct ScreenshotUtil {
  static void buildFilename(const XpAppScreenshot&, char*, size_t);
};
// ACTUAL_SCREENSHOT_FILENAME
static XpAppScreenshot boundaryView;
struct ActivityManager {
  struct {
    void (*screenshot_info)(XpAppScreenshotSink, void*);
  } compatibility{[](XpAppScreenshotSink sink, void* context) { sink(context, &boundaryView); }};
  ScreenshotInfo getScreenshotInfo() const;
} activityManager;
// ACTUAL_SCREENSHOT_INFO
struct XtcReaderActivity {
  struct {
    uint32_t page;
  } state;
  struct Book {
    std::string getTitle() const { return "XTC"; }
    uint32_t getPageCount() const { return 200; }
    uint8_t calculateProgress(uint32_t page) const { return xp_book_xtc_progress(1, page, getPageCount()); }
  };
  Book* xtc;
  ScreenshotInfo getScreenshotInfo() const;
};
// ACTUAL_XTC_PROGRESS
namespace pluginevents {
enum class Event { ReaderExit };
struct Var {
  const char* key;
  const char* value;
};
static int exitPercent = -1;
static void emit(Event event, const Var* vars, size_t count) {
  bool found = false;
  for (size_t i = 0; i < count; ++i) {
    const std::string key = vars[i].key;
    if (key == "percent") {
      const int value = std::stoi(vars[i].value);
      assert(value >= 0 && value <= 100);
      assert(event == Event::ReaderExit);
      exitPercent = value;
      found = true;
    }
  }
  assert(found);
}
}  // namespace pluginevents
struct {
  std::string openEpubPath = "/book.epub";
} APP_STATE;
// Synchronous native string leaf for the shipping state owner.
extern "C" void* xp_state_record() {
  static uintptr_t record[10];
  return record;
}
extern "C" XpStoreBytes xp_strings_read(const void*, size_t field) {
  assert(field == 0);
  const auto path = text(APP_STATE.openEpubPath);
  return {path.data, path.len};
}
// ACTUAL_EXIT
// Capture the shipping Rust sleep encoder at its byte sink.
extern "C" void xp_test_emit_sleep(const XpEpubLeaves*, const XpAppScreenshot*);
static void checkSleep(const XpAppScreenshot& info) {
  static XpPluginSubscriber subs[XP_PLUGIN_MAX_EVENT_PLUGINS]{{"fixture", "/plugins/fixture", 1 << 4}};
  static std::string payload;
  static XpPluginSequence sequence{};
  payload.clear();
  auto leaves = unexpectedEpubLeaves();
  leaves.subscribers = []() -> const XpPluginSubscriber* { return subs; };
  leaves.event_codec = [](XpPluginEventStorage*, XpPluginEmitOps* ops) -> XpPluginSequence* {
    if (!ops) return nullptr;
    *ops = {nullptr,
            [](void*) { return 1u; },
            [](void*) -> int64_t { return 42; },
            [](void*, XpPluginSpan s) {
              payload.append(reinterpret_cast<const char*>(s.data), s.len);
              return true;
            },
            nullptr,
            [](void*, size_t) { abort(); }};
    return &sequence;
  };
  leaves.event_append = [](XpPluginAppendStorage*, void*, const XpPluginSubscriber*, XpPluginOps* ops) {
    if (ops)
      *ops = {nullptr, [](void*, uint32_t op, uint64_t) -> uint64_t {
                if (op == XP_PLUGIN_FILE_WRITE) return payload.size();
                return op == XP_PLUGIN_FILE_OPEN;
              }};
  };
  xp_test_emit_sleep(&leaves, &info);
  assert(payload.find("\"percent\":\"" + std::to_string(info.progress_percent) + "\"") != std::string::npos);
  assert(payload.find("\"end_percent\":\"" + std::to_string(info.end_progress_percent) + "\"") != std::string::npos);
}
static void checkBoundaryConsumers(const XpAppScreenshot& view, int32_t exit) {
  boundaryView = view;
  const auto info = activityManager.getScreenshotInfo();
  assert(info.progressPercent == view.progress_percent);
  char filename[256];
  ScreenshotUtil::buildFilename(view, filename, sizeof(filename));
  const std::string percent = std::to_string(info.progressPercent);
  assert(info.progressPercent >= 0 && info.progressPercent <= 100);
  assert(filename == "/screenshots/Book/Book_ch65_p2_" + percent + "pct_0.bmp");
  const XpAppScreenshot xtcView{3, "Fixture", -1, 7, 20, 30, 35};
  for (int repeat = 0; repeat < 2; ++repeat) {
    ScreenshotUtil::buildFilename(xtcView, filename, sizeof(filename));
    assert(std::string(filename) == "/screenshots/Fixture/Fixture_p7_30pct_0.bmp");
  }
  ScreenshotUtil::buildFilename({}, filename, sizeof(filename));
  assert(std::string(filename) == "/screenshots/screenshot-0.bmp");
  checkSleep(view);
  emitExit(text(APP_STATE.openEpubPath), exit);
  assert(pluginevents::exitPercent == info.progressPercent);
  XtcReaderActivity::Book book;
  XtcReaderActivity xtc{{198}, &book};
  assert(xtc.getScreenshotInfo().endProgressPercent == 99);
  xtc.state.page = 199;
  assert(xtc.getScreenshotInfo().endProgressPercent == 100);
  xtc.state.page = 200;
  assert(xtc.getScreenshotInfo().endProgressPercent == 100);
  printf("screenshot filename, sleep.enter and reader.exit: PASS (%s)\n", percent.c_str());
}
