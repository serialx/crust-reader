#include <CrossPointState.h>
#include <HalStorage.h>
#include <Logging.h>

#include <cassert>
#include <memory>
#include <string_view>

namespace images {
using std::string;
using std::to_string;
using store_test::io;
using Names = std::vector<string>;

struct Scenario {
  Names first, second;
  SleepImageCycle cycle{};
  unsigned seed = 0, stride = 13;
  int failOpen = 0, shrink = 0, failAllocation = 0;
  string root;
  bool failPaint = false, failWrite = false, failAppend = false, interrupted = false;
};
const Scenario* script;
int opens, allocations, draws;
bool scripting = false;

long draw(long upper) {
  assert(upper > 0);
  long result = (script->seed + script->stride * draws++) % upper;
  io.push_back("random " + to_string(upper) + " " + to_string(result));
  return result;
}

extern "C" bool image_scratch(size_t length) {
  io.push_back("allocate " + to_string(length));
  return ++allocations != script->failAllocation;
}
template <typename T>
std::unique_ptr<T> makeUniqueNoThrow(size_t length) {
  return image_scratch(length) ? std::make_unique<T>(length) : nullptr;
}

struct Entry {
  string name;
  const Names* children;
  size_t offset = 0;
  bool shortened = false;
  ~Entry() { io.push_back("close " + name); }
};
struct HalFile {
  std::unique_ptr<Entry> entry;
  explicit operator bool() const { return !!entry; }
  void close() { entry.reset(); }
  bool isDirectory() const { return entry->children || entry->name == "dir.bmp"; }
  void getName(char* out, size_t size) const {
    io.push_back("name " + entry->name);
    std::snprintf(out, size, "%s", entry->name.c_str());
  }
  HalFile openNextFile() {
    assert(entry->children);
    const auto& list = *entry->children;
    io.push_back("next " + to_string(entry->offset));
    if (entry->shortened || entry->offset == list.size()) return {};
    return {std::unique_ptr<Entry>(new Entry{list[entry->offset++], nullptr})};
  }
  bool seek(size_t offset) {
    io.push_back("seek " + entry->name + " " + to_string(offset));
    return !entry->name.starts_with("noseek");
  }
  int read(uint8_t* out, size_t len) {
    static constexpr uint8_t png[] = {137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 'I', 'H', 'D',
                                      'R', 0,  0,  0,  1,  0,  0,  0,  1, 8, 6, 0,  0,   0};
    assert(len == sizeof(png));
    io.push_back("read " + entry->name + " " + to_string(len));
    memcpy(out, png, len);
    if (entry->name.starts_with("bad")) out[0] = 0;
    return entry->name.starts_with("short") ? len - 1 : len;
  }
};
struct {
  HalFile open(const char* path) {
    io.push_back(string("open ") + path);
    if (++opens == script->failOpen) return {};
    return {std::unique_ptr<Entry>(
        new Entry{path, path[1] == '.' ? &script->first : &script->second, 0, opens == script->shrink})};
  }
} Storage;
enum class BmpReaderError { Ok, Invalid };
struct Bitmap {
  HalFile& file;
  BmpReaderError parseHeaders() {
    io.push_back("bitmap " + file.entry->name);
    return file.entry->name.starts_with("bad") ? BmpReaderError::Invalid : BmpReaderError::Ok;
  }
};

extern "C" bool image_draw(const char* path) {
  io.push_back(string("paint ") + path);
  return script->root == path || (strchr(path + 1, '/') && !script->failPaint);
}
void delay(unsigned ms) { io.push_back("delay " + to_string(ms)); }
struct DetachedRows {};
struct SleepActivity {
  bool shown = true;
  void renderCustomSleepScreen();
  void renderTransparentCustomSleepScreen(DetachedRows*);
  bool renderCustomSleepBmp(const string& path) { return image_draw(path.c_str()); }
  bool renderSleepOverlayPath(const string& path, DetachedRows*) { return image_draw(path.c_str()); }
  void renderDefaultSleepScreen() { shown = false; }
};
extern "C" bool xp_png_sleep_header(const uint8_t*, size_t);

// Compare resource events. The fixture does not capture selector diagnostics.
#undef LOG_DBG
#undef LOG_ERR
#define LOG_DBG(...) ((void)0)
#define LOG_ERR(...) ((void)0)
#include "selection.inc"

// Each successful open transfers one handle to the Rust fixture.
HalFile* loan(HalFile file) { return file ? new HalFile(std::move(file)) : nullptr; }
extern "C" HalFile* image_open(const char* path) { return loan(Storage.open(path)); }
extern "C" HalFile* image_next(HalFile* dir) { return loan(dir->openNextFile()); }
extern "C" void image_close(HalFile* file) { delete file; }
extern "C" bool image_directory(HalFile* file) { return file->isDirectory(); }
extern "C" void image_name(HalFile* file, char* name, size_t len) { file->getName(name, len); }
extern "C" bool image_bitmap(HalFile* file) { return Bitmap{*file}.parseHeaders() == BmpReaderError::Ok; }
extern "C" bool image_seek(HalFile* file) { return file->seek(0); }
extern "C" size_t image_read(HalFile* file, uint8_t* out, size_t len) { return file->read(out, len); }
extern "C" void image_delay(uint32_t ms) { delay(ms); }
extern "C" uint32_t image_random(uint32_t upper) { return random(upper); }
extern "C" void image_cycle(bool overlay, SleepImageCycle* out) {
  *out = overlay ? APP_STATE.overlayCycle : APP_STATE.sleepCycle;
}
extern "C" void image_publish(bool overlay, SleepImageCycle cycle) {
  (overlay ? APP_STATE.overlayCycle : APP_STATE.sleepCycle) = cycle;
}
extern "C" bool test_select_image(bool overlay);
extern "C" uint16_t test_cycle_next(SleepImageCycle*, uint16_t);

struct Result {
  std::vector<string> events;
  string bytes;
  uint32_t count, state;
  bool shown;
  bool operator==(const Result&) const = default;
};
Result run(bool rust, bool overlay) {
  opens = draws = allocations = 0;
  auto& file = store_test::files[CrossPointState::getFilePath()];
  APP_STATE.sleepCycle = {7, 3};
  APP_STATE.overlayCycle = {13, 6};
  image_publish(overlay, script->cycle);
  assert(APP_STATE.saveToFile());  // The earlier save stays on disk on failure.
  store_test::failWrite = script->failWrite;
  store_test::interruptWrite = script->interrupted;
  String::appendCalls = 0;
  String::failAppendAt = script->failAppend ? 1 : -1;
  io.clear();
  SleepActivity activity;
  if (rust) {
    activity.shown = test_select_image(overlay);
  } else if (overlay) {
    activity.renderTransparentCustomSleepScreen(nullptr);
  } else {
    activity.renderCustomSleepScreen();
  }
  String::failAppendAt = -1;
  store_test::failWrite = false;
  store_test::interruptWrite = false;
  SleepImageCycle cycle;
  image_cycle(overlay, &cycle);
  return {std::move(io), file, cycle.count, cycle.state, activity.shown};
}

unsigned pairs;
void compare(const Scenario& scenario) {
  script = &scenario;
  for (bool overlay : {false, true}) {
    const auto before = run(false, overlay);
    const auto after = run(true, overlay);
    if (before != after) {
      std::fprintf(stderr, "Sleep image case %u overlay=%d differs\n", pairs, overlay);
      const auto mismatch =
          std::mismatch(before.events.begin(), before.events.end(), after.events.begin(), after.events.end());
      if (mismatch.first != before.events.end()) std::fprintf(stderr, "native %s\n", mismatch.first->c_str());
      if (mismatch.second != after.events.end()) std::fprintf(stderr, "rust %s\n", mismatch.second->c_str());
      std::abort();
    }
    ++pairs;
  }
}

void check() {
  scripting = true;
  Scenario sequence;
  script = &sequence;
  unsigned steps = 0;
  for (uint16_t count : {1, 2, 3, 5, 10, 15, 16, 17, 37, 32769, 65535}) {
    SleepImageCycle native{}, rust{};
    for (unsigned i = 0; i < 3u * count; ++i) {
      sequence.seed = i;
      draws = 0;
      io.clear();
      const auto expected = native.next(count);
      const auto events = std::move(io);
      io.clear();
      draws = 0;
      assert(test_cycle_next(&rust, count) == expected);
      assert(events == io && native.count == rust.count && native.state == rust.state);
      ++steps;
    }
  }

  compare({});
  compare({{"", ".hidden.bmp", "dir.bmp", "note.txt"}, {}});
  compare({{"a.bmp"}, {"b.bmp"}});
  for (const auto* root : {"/sleep.bmp", "/sleep-overlay.bmp", "/sleep-overlay.png"}) {
    compare({.first = {"other.bmp"}, .root = root});
  }
  compare({.first = {"bad.png", "short.png", "noseek.png"}, .second = {"valid.PnG"}});
  compare({.first = {".hidden.bmp", "dir.bmp", "ignore", "", "책.BmP"}, .second = {"other.png"}});
  compare({.first = {"a.bmp"}, .failAllocation = 1});
  compare({.first = {"a.bmp"}, .failWrite = true});
  compare({.first = {"a.bmp"}, .failAppend = true});
  compare({.first = {"a.bmp"}, .interrupted = true});
  compare({.first = {string(251, 'a') + ".bmp"}});
  // A stale count restarts on the last image. Failure on the next
  // reopen or bitmap allocation must still paint that deferred path.
  compare({.first = {"bad.bmp", "last.bmp", "other.bmp"}, .cycle = {0x40003, 1}, .failOpen = 4});
  compare({.first = {"other.bmp", "last.bmp", "bad.bmp"}, .cycle = {0x40003, 1}, .failAllocation = 2});
  compare({.first = {"a.bmp"}, .failPaint = true});
  compare({.first = {"a.bmp"}, .cycle = {1, 0}});
  // All sixteen attempts repeat the old seed and tie on overlap.
  compare({.first = {"a.bmp", "b.bmp", "c.bmp"}, .cycle = {3, 0}, .stride = 0});
  compare({.first = {"a.bmp", "bad.bmp"}, .second = {"bad2.bmp"}, .cycle = {0x10003, 0}});
  compare({.first = {"a.bmp", "bad.bmp"}, .second = {"c.bmp"}, .cycle = {0x10003, 0}});
  for (int fail = 0; fail <= 6; ++fail) {
    Scenario changed{{"a.bmp", "bad.bmp"}, {"c.bmp", "d.bmp"}};
    changed.failOpen = fail;
    compare(changed);
    changed.failOpen = 0;
    changed.shrink = fail;
    compare(changed);
  }
  compare({.first = {"a.bmp", "bad.bmp"}, .second = {"c.bmp"}, .failAllocation = 2});
  for (unsigned mask = 0; mask < 32; ++mask) {
    Scenario mixed;
    for (unsigned i = 0; i < 5; ++i) {
      (i < 2 ? mixed.first : mixed.second).push_back((mask & (1 << i) ? "good" : "bad") + to_string(i) + ".bmp");
    }
    for (unsigned seed = 0; seed < 8; ++seed) {
      mixed.seed = seed;
      for (const auto cycle : {SleepImageCycle{}, SleepImageCycle{5, seed % 5}, SleepImageCycle{0x10005, seed % 5},
                               SleepImageCycle{0x60005, 1}, SleepImageCycle{0x10005, 0xffff}, SleepImageCycle{3, 1}}) {
        mixed.cycle = cycle;
        compare(mixed);
      }
    }
  }
  // Cap the second scan at UINT16_MAX and check the partial final map byte.
  Scenario maximum{Names(65533, "bad.bmp"), {"bad2.bmp", "last.bmp", "past.bmp"}};
  compare(maximum);
  scripting = false;
  std::printf("%u paired cycle steps and %u paired image selections matched\n", steps, pairs);
}
}  // namespace images
