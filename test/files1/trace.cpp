// Compile the firmware HAL adapters against a deliberately small tracing file.
#include <algorithm>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <memory>
#include <string>
#include <vector>

#include "order.h"

static bool caughtTie;
static int fault;
static unsigned retry;
static int live;
static uintptr_t firstSlot;

template <typename T>
auto makeUniqueNoThrow(size_t n) {
  return std::make_unique<T>(n);
}
struct HalFile {
  int id = -1;
  int cursor = 0;
  explicit HalFile(int i = -1) : id(i) {
    if (fault >= 11) {
      // Compare the slot address only. Never inspect a previous object.
      const auto slot = reinterpret_cast<uintptr_t>(this);
      if (live || (firstSlot && slot != firstSlot)) abort();
      puts(firstSlot ? "reuse" : "first");
      firstSlot = slot;
    }
    ++live;
    printf("new %d\n", id);
  }
  ~HalFile() {
    printf("drop %d\n", id);
    --live;
  }
  explicit operator bool() const { return id >= 0; }
  bool close() {
    printf("close %d\n", id);
    return fault != 5;
  }
  bool isDirectory() const {
    printf("dir %d\n", id);
    return id == 0 || id == 3;
  }
  void rewindDirectory() {
    puts("rewind");
    cursor = 0;
  }
  size_t position() const {
    printf("position %d\n", cursor);
    return cursor;
  }
  bool hasReadError() const {
    puts("error");
    return cursor == 5;
  }
  bool seekSet(size_t n) {
    printf("seek %zu\n", n);
    cursor = n;
    return fault != 3;
  }
  HalFile openNextFile() {
    printf("next %d\n", cursor);
    if (++cursor == 5 && ((fault == 2 && !retry++) || fault == 3 || fault == 4)) return HalFile();
    return HalFile(cursor > 5 ? -1 : cursor);
  }
  size_t getName(char* out, size_t n) const {
    const char* names[] = {"", "10.txt", ".hidden.txt", "2", "file.bin", "02.txt"};
    printf("name %d %zu\n", id, n);
    return snprintf(out, n, "%s", names[id]);
  }
  int read(void* data, size_t n) {
    printf("read %zu\n", n);
    memset(data, 0, n);
    return fault == 4 ? n - 1 : n;
  }
  uint32_t modificationTime() { return 9; }
  uint64_t fileSize64() { return 64; }
  size_t write(const void*, size_t n) { return n; }
};
struct {
  HalFile open(const char* path) {
    printf("open %s\n", path);
    return HalFile(fault == 1 || !strcmp(path, "/invalid") ? -1 : 0);
  }
  void openFileForRead(const char* tag, const char* path, HalFile& f) {
    printf("openRead %s %s\n", tag, path);
    f.id = fault == 1 || !strcmp(path, "/invalid") ? -1 : 1;
  }
  void openFileForWrite(const char* tag, const char* path, HalFile& f) {
    printf("openWrite %s %s\n", tag, path);
    f.id = -1;
  }
  bool exists(const char* path) {
    printf("exists %s\n", path);
    return !strcmp(path, "/.crosspoint");
  }
  bool mkdir(const char*) { abort(); }
  bool remove(const char* p) {
    printf("remove %s\n", p);
    return fault != 5;
  }
  bool rmdir(const char* p) { return remove(p); }
} Storage;
struct {
  bool showHiddenFiles;
} SETTINGS;

#define xp_book_less originalLess
#define xp_book_show_hidden originalHidden
#include "leaves.inc"
#undef xp_book_less
#undef xp_book_show_hidden

extern "C" bool xp_book_less(const char* a, const char* b) {
  if (fault == 9 || fault == 10) printf("less %s %s\n", a, b);
  return originalLess(a, b);
}

extern "C" bool xp_book_show_hidden() {
  if (fault == 9 || fault == 10) puts("hidden?");
  return originalHidden();
}

extern "C" void scenario(int i) {
  if (!i) setvbuf(stdout, nullptr, _IONBF, 0);
  if (live) abort();
  firstSlot = 0;
  fault = i;
  retry = 0;
  SETTINGS.showHiddenFiles = i == 6 || i == 10;
  printf("case %d\n", i);
}
extern "C" void checkOrder(const char** input, const char** actual, size_t count) {
  std::vector<const char*> expected(input, input + count);
  board::sort(expected.data(), expected.data() + count, FsHelpers::directoryEntryLess);
  // The first nonempty case is deliberately all numeric ties in each kind.
  if (count && !caughtTie) {
    std::vector<const char*> mutant(input, input + count);
    std::stable_sort(mutant.begin(), mutant.end(), FsHelpers::directoryEntryLess);
    if (mutant == expected) abort();
    caughtTie = true;
  }
  if (!std::equal(expected.begin(), expected.end(), actual)) abort();
}
extern "C" unsigned heapCases() { return caughtTie ? board::fallbacks : 0; }
