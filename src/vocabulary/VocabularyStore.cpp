#include "VocabularyStore.h"

#include <HalClock.h>
#include <HalMemory.h>
#include <HalStorage.h>
#include <Logging.h>
#include <common/FsApiConstants.h>
#include <esp_random.h>
#include <xp_app.h>

#include <cmath>
#include <cstdio>
#include <cstring>
#include <ctime>

#include "util/Dictionary.h"
#include "util/HtmlToPlainText.h"

namespace {
struct LookupView {  // cppcheck-suppress-begin unusedStructMember
  XpAppText word, headword, definition, title, author, series, chapter;
  float index;
  uint32_t offset;
  uint16_t page, spine;
  bool html;
};  // cppcheck-suppress-end unusedStructMember // Read by Rust through xp_notes_append in notes/mod.rs:242.
XpAppText view(std::string_view text) { return {reinterpret_cast<const uint8_t*>(text.data()), text.size()}; }
}  // namespace
extern "C" bool xp_notes_append(HalFile*, const LookupView*);

bool VocabularyStore::append(const VocabularyContext& c, std::string_view word, std::string_view headword,
                             std::string_view definition, bool html) {
  const LookupView data{view(word),     view(headword), view(definition), view(c.title),
                        view(c.author), view(c.series), view(c.chapter),  c.seriesIndex.value_or(NAN),
                        c.startOffset,  c.page,         c.spine,          html};
  HalFile file;
  return xp_notes_append(&file, &data);
}

extern "C" bool xp_notes_open(HalFile* file) {
  *file = Storage.open(VocabularyStore::FILE_PATH, O_RDWR | O_CREAT | O_AT_END);
  return bool(*file);
}
extern "C" size_t xp_notes_size(HalFile* file) { return file->fileSize(); }
extern "C" bool xp_notes_seek(HalFile* file, size_t offset) { return file->seek(offset); }
extern "C" int xp_notes_last(HalFile* file) { return file->read(); }
extern "C" bool xp_notes_read(HalFile* file, void* bytes, size_t n) {
  return file->read(bytes, n) == static_cast<int>(n);
}
extern "C" bool xp_notes_write(HalFile* file, const char* bytes, size_t n) { return file->write(bytes, n) == n; }
extern "C" bool xp_notes_truncate(HalFile* file, size_t n) { return file->truncate(n); }
extern "C" bool xp_notes_newline(HalFile* file) { return file->write(static_cast<uint8_t>('\n')) == 1; }
extern "C" bool xp_notes_close(HalFile* file) { return file->close(); }
extern "C" void xp_notes_log(const char* message) { LOG_ERR("VOCAB", "%s", message); }
extern "C" bool xp_notes_heap(size_t n) {
  const auto heap = HalMemory::getDefaultHeap();
  return heap.largestBlockBytes >= n + 1 && heap.freeBytes >= n + 8192;
}
extern "C" size_t xp_notes_plain(char* bytes, size_t n) {
  return htmlToPlainTextInPlace(bytes, n, DICTIONARY_PLAIN_HEADWORD_MARKER);
}
extern "C" size_t xp_notes_index(float index, char* out) {
  snprintf(out, 32, "%.7g", static_cast<double>(index));
  return strlen(out);
}
extern "C" int64_t xp_notes_id(char* id) {
  snprintf(id, 33, "%08lx%08lx%08lx%08lx", static_cast<unsigned long>(esp_random()),
           static_cast<unsigned long>(esp_random()), static_cast<unsigned long>(esp_random()),
           static_cast<unsigned long>(esp_random()));
  struct tm local = {};
  if (halClock.localTime(local) && local.tm_year >= 120) return mktime(&local);
  const time_t systemTime = time(nullptr);
  return systemTime >= 1577836800 ? systemTime : 0;
}
