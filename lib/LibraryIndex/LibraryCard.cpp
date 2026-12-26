#include <Arduino.h>
#include <HalStorage.h>
#include <Logging.h>
#include <Memory.h>
#include <xp_ffi.h>

#include "LibraryFormat.h"

#ifdef XP_APP_TEST
#include <LibraryMetadata.h>
#endif

// One stationary slot per open file. The caller supplies the storage and
// destroys the object even when the card refuses the open.
static_assert(sizeof(HalFile) <= (sizeof(void*) == 4 ? 4 : 12) * sizeof(void*));
static_assert(alignof(HalFile) <= alignof(void*));

extern "C" {
bool xp_card_open(HalFile* out, const char* path) {
  new (out) HalFile(Storage.open(path));
  return bool(*out);
}
bool xp_card_read_open(HalFile* out, const char* path) {
  new (out) HalFile();
  Storage.openFileForRead("LIBIDX", path, *out);
  return bool(*out);
}
bool xp_card_write_open(HalFile* out, const char* path) {
  new (out) HalFile();
  Storage.openFileForWrite("LIBIDX", path, *out);
  return bool(*out);
}
bool xp_card_next(HalFile* out, HalFile* dir) {
  new (out) HalFile(dir->openNextFile());
  return bool(*out);
}
void xp_card_drop(HalFile* f) { f->~HalFile(); }
bool xp_card_close(HalFile* f) { return f->close(); }
bool xp_card_directory(HalFile* f) { return f->isDirectory(); }
void xp_card_rewind(HalFile* f) { f->rewindDirectory(); }
size_t xp_card_name(HalFile* f, char* out, size_t n) { return f->getName(out, n); }
uint32_t xp_card_time(HalFile* f) { return f->modificationTime(); }
uint64_t xp_card_size(HalFile* f) { return f->fileSize64(); }
size_t xp_card_position(HalFile* f) { return f->position(); }
bool xp_card_seek(HalFile* f, size_t offset) { return f->seekSet(offset); }
int xp_card_read(HalFile* f, uint8_t* data, size_t n) { return f->read(data, n); }
size_t xp_card_write(HalFile* f, const uint8_t* data, size_t n) { return f->write(data, n); }
bool xp_card_exists(const char* path) { return Storage.exists(path); }
bool xp_card_remove(const char* path) { return Storage.remove(path); }
bool xp_card_mkdir(const char* path) { return Storage.mkdir(path); }
bool xp_card_rename(const char* from, const char* to) { return Storage.rename(from, to); }
uint32_t xp_card_now() { return millis(); }
void xp_card_yield() { delay(1); }
uint8_t* xp_card_zeroed(size_t bytes) { return makeUniqueNoThrow<uint8_t[]>(bytes).release(); }
void xp_card_free(uint8_t* data) { delete[] data; }

void xp_card_error(const char* text) { LOG_ERR("LIBIDX", "%s", text); }
void xp_card_number(const char* prefix, unsigned n, const char* suffix) {
  LOG_ERR("LIBIDX", "%s%u%s", prefix, n, suffix);
}
void xp_card_rejected(uint8_t status) {
  LOG_INF("LIBIDX", "index rejected: %s", library::clixValidityName(static_cast<library::ClixValidity>(status)));
}
void xp_card_info(const char* text, const char* tail) { LOG_INF("LIBIDX", "%s%s", text, tail); }
void xp_card_debug(const char* phase, unsigned ms) { LOG_DBG("LIBIDX", "phase %s: %ums", phase, ms); }
void xp_card_sort(const char* order, unsigned bytes) {
  LOG_DBG("LIBIDX", "%s sort alloc: %u bytes, heap %u, max block %u", order, bytes,
          static_cast<unsigned>(ESP.getFreeHeap()), static_cast<unsigned>(ESP.getMaxAllocHeap()));
}
void xp_card_missing(const char* path) { LOG_DBG("LIBIDX", "no metadata for %s", path); }
void xp_card_stage_failed(const char* path) { LOG_ERR("LIBIDX", "folder stage write failed: %s", path); }
void xp_card_short(unsigned got, unsigned need) {
  LOG_ERR("LIBIDX", "folder stage truncated: read %u of %u bytes", got, need);
}
void xp_card_unsorted(unsigned n) {
  LOG_INF("LIBIDX", "%u books: sort allocation unavailable; index kept in walk order", n);
}
void xp_card_incomplete(bool failed, bool closed, unsigned written, unsigned expected) {
  LOG_ERR("LIBIDX", "emit incomplete (I/O %s, close %s, size %u vs %u) — keeping the old index",
          failed ? "failed" : "ok", closed ? "ok" : "failed", written, expected);
}
void xp_card_unchanged(unsigned reused, unsigned parsed, unsigned ms) {
  LOG_INF("LIBIDX", "unchanged: %u reused, %u parsed, no replacement, %ums", reused, parsed, ms);
}
void xp_card_summary(const XpLibraryStats& stats) {
  (void)stats;
  LOG_INF("LIBIDX",
          "%s: %u books, %u folders, %u parsed, %u metadata reused, replaced %u, %u dup dropped, %u unreadable, %ums",
          stats.replaced ? "built" : "FAILED", static_cast<unsigned>(stats.books), static_cast<unsigned>(stats.folders),
          static_cast<unsigned>(stats.parsed), static_cast<unsigned>(stats.reused),
          static_cast<unsigned>(stats.replaced), static_cast<unsigned>(stats.duplicates),
          static_cast<unsigned>(stats.unreadable), static_cast<unsigned>(stats.walk_ms));
}
#ifdef XP_APP_TEST
bool xp_test_card_metadata(const uint8_t* path, const uint8_t** title, size_t* n, const uint8_t** author, size_t* m) {
  return fake::metadata(path, title, n, author, m);
}
#endif
}

#ifdef XP_APP_TEST
#include <cstring>

#include "LibraryBuilder.h"
extern "C" bool xp_test_card_build(const uint8_t*, size_t, XpLibraryStats*, bool);
extern "C" bool xp_test_card_dirty(bool);
namespace library {
const XpLibraryServices* homeRebuildServices(void*, uint8_t**, const XpLibraryStats*) { return nullptr; }
const char* libraryIndexPath() { return "/.crosspoint/library.idx"; }
bool buildLibraryIndex(const char* root, BuildStats& stats, bool metadata) {
  static_assert(sizeof(BuildStats) == sizeof(XpLibraryStats));
  static_assert(offsetof(BuildStats, outOfMemory) == offsetof(XpLibraryStats, out_of_memory));
  static_assert(offsetof(BuildStats, indexReplaced) == offsetof(XpLibraryStats, replaced));
  return xp_test_card_build(reinterpret_cast<const uint8_t*>(root), strlen(root) + 1,
                            reinterpret_cast<XpLibraryStats*>(&stats), metadata);
}
bool markLibraryIndexDirty() { return xp_test_card_dirty(true); }
bool isLibraryIndexDirty() { return xp_test_card_dirty(false); }
bool isLibraryBookFile(std::string_view path) {
  return xp_library_book(reinterpret_cast<const uint8_t*>(path.data()), path.size());
}
}  // namespace library
#endif
