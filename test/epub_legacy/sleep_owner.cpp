// Exercise the real resolved-cache constructor, accessors and codec release in isolation.
#include <Epub.h>

#include <algorithm>
#include <cassert>
#include <cstdio>
#include <cstdlib>
#include <memory>
#include <new>
#include <string>

namespace {
struct alignas(std::max_align_t) Header {
  size_t bytes;
};
size_t live, peak, largest, requests;
bool refuse;
}  // namespace

void* operator new(size_t bytes) {
  auto* h = static_cast<Header*>(std::malloc(sizeof(Header) + bytes));
  if (!h) std::abort();
  h->bytes = bytes;
  live += bytes;
  peak = std::max(peak, live);
  largest = std::max(largest, bytes);
  return h + 1;
}
void operator delete(void* p) noexcept {
  if (!p) return;
  auto* h = static_cast<Header*>(p) - 1;
  live -= h->bytes;
  std::free(h);
}
void operator delete(void* p, size_t) noexcept { ::operator delete(p); }

template <class T, class... Args>
static std::unique_ptr<T> reserveOwner(Args&&... args) {
  ++requests;
  return refuse ? nullptr : std::make_unique<T>(std::forward<Args>(args)...);
}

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
