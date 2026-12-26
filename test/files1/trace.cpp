// Compile the firmware HAL adapters against a deliberately small tracing file.
#include <algorithm>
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
struct HalFile {
  int id = -1;
  int cursor = 0;
  explicit HalFile(int i = -1) : id(i) {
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
    return HalFile(fault == 1 ? -1 : 0);
  }
  void openFileForRead(const char* tag, const char* path, HalFile& f) {
    printf("openRead %s %s\n", tag, path);
    f.id = fault == 1 ? -1 : 1;
  }
  void openFileForWrite(const char*, const char*, HalFile&) {}
  bool remove(const char* p) {
    printf("remove %s\n", p);
    return fault != 5;
  }
  bool rmdir(const char* p) { return remove(p); }
} Storage;
struct {
  bool showHiddenFiles;
} SETTINGS;

#include "leaves.inc"

extern "C" void scenario(int i) {
  if (!i) setvbuf(stdout, nullptr, _IONBF, 0);
  if (live) abort();
  fault = i;
  retry = 0;
  SETTINGS.showHiddenFiles = i == 6;
  printf("case %d\n", i);
}
extern "C" void checkOrder(const char** input, const char** actual, size_t count) {
  std::vector<const char*> expected(input, input + count);
  board::sort(expected.data(), expected.data() + count, FsHelpers::directoryEntryLess);
  if (!caughtTie) {
    std::vector<const char*> mutant(input, input + count);
    std::stable_sort(mutant.begin(), mutant.end(), FsHelpers::directoryEntryLess);
    caughtTie = mutant != expected;
  }
  if (!std::equal(expected.begin(), expected.end(), actual)) abort();
}
extern "C" unsigned heapCases() { return caughtTie ? board::fallbacks : 0; }
