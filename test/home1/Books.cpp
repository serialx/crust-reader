#include <HalStorage.h>
#include <Logging.h>
#include <Memory.h>

#include <cstring>
#include <iostream>

#include "BookCacheUtils.h"
#include "NextBookFinder.h"

struct {
  bool showHiddenFiles = false;
} SETTINGS;

#include "book.inc"

#ifdef CANDIDATE
extern "C" void home_test_sleep(const char*);
#else
static void home_test_sleep(const char* path) { sleepImageChanged(path); }
#endif

int main() {
  for (int hidden = 0; hidden <= 1; ++hidden) {
    SETTINGS.showHiddenFiles = hidden;
    fake::reset();
    for (auto path : {"/b1.txt", "/b11.xtch", "/b002.md", "/B1.TXT", "/b2.MD", "/b3.xtc", "/b2.epub", "/.hidden.txt",
                      "/b0.bmp", "/folder/nested.md", "/\xff.txt", "/z.png"})
      fake::add(path);
    for (auto current : {"!", "b1.txt", "b2.md", "z.png"}) {
      for (const auto& s : NextBookFinder::findNextBooks(current, 3)) std::cout << s << '\n';
      for (int fail = -1; fail < 6; ++fail) {
        fake::failAlloc = fail;
        std::unique_ptr<char[]> labels[3];
        int n = NextBookFinder::readNextLabels("/", current, labels, 3);
        std::cout << n << '\n';
        for (int i = 0; i < n; ++i) std::cout << labels[i].get() << '\n';
      }
      fake::failAlloc = -1;
    }
  }
  for (auto changed : {sleepImageChanged, home_test_sleep}) {
    for (auto path : {"///SLEEP.bmp", "/.SLeep/a", "/sleep/a", "/sleep", "/foo/sleep.bmp", "/sleep.bmp.tmp"}) {
      fake::reset();
      for (auto name : {"sleep_1.bmp", "sleep_2.bmp", "sleep_.bmp", "sleep_frame.bin", "Sleep_1.bmp", "sleep_1.BMP",
                        "epub_", "xtc_1", "txt_2", "other", "epub"}) {
        fake::add(std::string("/.crosspoint/") + name);
        std::cout << isBookCacheDirectoryName(name);
      }
      changed(path);
      for (bool deleted : {false, true}) xp_web_clear_cache(path, "/.crosspoint/epub_", deleted);
      for (const auto& event : fake::trace) std::cout << event << '\n';
      for (const auto& [name, file] : fake::files) std::cout << name << '\n';
    }
  }
}
