// Exercise the real resolved-cache constructor, accessors and codec release in isolation.
#include <Epub.h>

#include <algorithm>
#include <cassert>
#include <cstdio>
#include <cstdlib>
#include <memory>
#include <new>
#include <string>

#include "OwnerAllocations.h"

static const char* panelGrayLevelsTag() { return "_lv004488ff"; }
#define makeUniqueNoThrow reserveOwner
// OWNER

int main(int argc, char** argv) {
  assert(argc > 1);
  for (int i = 1; i < argc; ++i) {
    for (auto* cache :
         {"/.crosspoint/epub_42", "/.crosspoint/epub_18446744073709551615_18446744073709551615_4294967295"}) {
      for (bool deny : {true, false}) {
        const auto start = live;
        peak = start;
        largest = requests = 0;
        refuse = deny;
        auto* book = xp_native_sleep_codec(argv[i], cache);
        assert(requests == 1 && (book == nullptr) == deny);
        if (book) {
          std::printf("%s %s\n", book->getPath().c_str(), book->getCachePath().c_str());
          for (bool crop : {false, true}) {
            for (bool original : {false, true}) std::puts(book->getCoverBmpPath(crop, original).c_str());
          }
          for (int height : {1, 120, 320}) std::puts(book->getThumbBmpPath(height).c_str());
          xp_native_sleep_codec_drop(book);
        }
        std::printf("%zu %zu %zu\n", peak - start, largest, live - start);
      }
    }
  }
}
