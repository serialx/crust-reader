// Observe the calls on both sides of the Rust loan, including rejected
// placements. The failure flag belongs to this test executable only.
#define xp_card_directory realDirectory
#define xp_card_rewind realRewind
#define xp_card_remove realRemove
#define xp_card_rmdir realRmdir
#define xp_card_rename realRename
#define xp_book_remove_dir realTree
#define xp_card_open realOpen
#define xp_card_next realNext
#define xp_card_name realName
#define xp_card_position realPosition
#define xp_card_read_error realError
#define xp_card_seek realSeek
#define xp_card_drop realDrop
#define xp_card_close realClose
#include "BookPhysical.cpp"
#include "LibraryCard.cpp"
#undef xp_card_directory
#undef xp_card_rewind
#undef xp_card_remove
#undef xp_card_rmdir
#undef xp_card_rename
#undef xp_book_remove_dir
#undef xp_card_open
#undef xp_card_next
#undef xp_card_name
#undef xp_card_position
#undef xp_card_read_error
#undef xp_card_seek
#undef xp_card_drop
#undef xp_card_close

#include "boot.h"

void interruptRead();
uint32_t tick() { return 0; }
static bool refuseSeek;
static bool interrupt;

void check(bool ok, const char* name) {
  if (!ok) unserved(name);
}
extern "C" [[noreturn]] void unserved(const char* name) {
  std::fprintf(stderr, "unserved %s\n", name);
  std::abort();
}

extern "C" {
void faults(bool seek) {
  interrupt = true;
  refuseSeek = seek;
  std::printf("event interrupt, refuse seek %d\n", seek);
}
bool xp_card_directory(HalFile* f) {
  const bool dir = realDirectory(f);
  std::printf("event directory %d\n", dir);
  return dir;
}
void xp_card_rewind(HalFile* f) {
  std::puts("event rewind");
  realRewind(f);
}
bool xp_card_remove(const char* path) {
  std::printf("event remove %s\n", path);
  return realRemove(path);
}
bool xp_card_rmdir(const char* path) {
  std::printf("event rmdir %s\n", path);
  return realRmdir(path);
}
bool xp_card_rename(const char* from, const char* to) {
  std::printf("event rename %s %s\n", from, to);
  return realRename(from, to);
}
bool xp_book_remove_dir(const char* path) {
  std::printf("event tree %s\n", path);
  return realTree(path);
}
bool xp_card_open(HalFile* out, const char* path) {
  const bool ok = realOpen(out, path);
  std::printf("event open %s %d\n", path, ok);
  return ok;
}
bool xp_card_next(HalFile* out, HalFile* dir) {
  if (interrupt) {
    interrupt = false;
    interruptRead();
  }
  const bool ok = realNext(out, dir);
  std::printf("event next %d\n", ok);
  return ok;
}
size_t xp_card_name(HalFile* file, char* dst, size_t size) {
  const auto n = realName(file, dst, size);
  std::printf("event name %.*s\n", int(n), dst);
  return n;
}
size_t xp_card_position(HalFile* file) {
  const auto n = realPosition(file);
  std::printf("event position %zu\n", n);
  return n;
}
bool xp_card_read_error(HalFile* file) {
  const bool error = realError(file);
  std::printf("event latch %d\n", error);
  return error;
}
bool xp_card_seek(HalFile* file, size_t cursor) {
  const bool ok = !refuseSeek && realSeek(file, cursor);
  std::printf("event seek %zu %d\n", cursor, ok);
  return ok;
}
bool xp_card_close(HalFile* f) {
  std::puts("event close");
  return realClose(f);
}
void xp_card_drop(HalFile* f) {
  realDrop(f);
  std::puts("event drop");
}
}
