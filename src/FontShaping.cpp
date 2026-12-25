#include <Arduino.h>
#include <ComplexShaper.h>
#include <FlashBlobCache.h>
#include <HalStorage.h>
#include <IndicReorder.h>
#include <Logging.h>
#include <OtTable.h>
#include <ShapingTokens.h>
#include <Utf8.h>
#include <VectorFontSupport.h>
#include <xp_vector_physical.h>

#include <cstring>
#include <memory>
#include <new>
#include <string>

namespace {
struct Source {
  const char* path;
  uint32_t style;
#if CROSSPOINT_VECTOR_FONTS
  uint32_t scale;
  XpFtSource vector;
#endif
};

struct BlobSource {
  BlobSource* next = nullptr;
  char path[128]{};  // The length limit of a loaded face, sdfont/owner.rs.
  uint32_t style = 0;
  uint32_t offset = 0;
  uint32_t length = 0;
  uint32_t key = 0;
  ComplexShaper shaper;
};

// One shaper for each font file and style in use, the last used one first.
// CrossPoint 2.1.0 has one for each style of a loaded font. They hold their
// tables and the shaped runs, about 7 KB, until the fonts are unloaded or their
// caches are released (xp_native_shape_release). ComplexShaper shares the
// tables of equal fonts and keeps at most two without PSRAM. The shared lock
// serializes changes to this list with shaping. Only the path of a font is
// retained. No SD handle or borrowed source crosses calls.
BlobSource* kept = nullptr;
unsigned depth = 0;
// The three interface sizes and the reader font, regular and bold.
constexpr unsigned kMaxKept = 8;
// Below this much free heap a text keeps no shaper, and a scope only one.
#ifdef BOARD_HAS_PSRAM
constexpr uint32_t kKeepFreeHeap = 0;
#else
constexpr uint32_t kKeepFreeHeap = 48 * 1024;
#endif

void dropKept(BlobSource** link) {
  while (BlobSource* source = *link) {
    *link = source->next;
    delete source;
  }
}

// Runs after each text and each scope. A failed load waits before it is tried
// again, and only a scope keeps that wait.
void trimKept() {
  if (!kept) return;
  const bool tight = ESP.getFreeHeap() < kKeepFreeHeap;
  if (!depth && (tight || kept->shaper.waitsForRetry())) {
    dropKept(&kept);
  } else if (tight) {
    dropKept(&kept->next);
  }
  // The kept runs serve the next draw. Only new words need a plan again.
  if (!depth) ComplexShaper::releaseWorkspace();
}

// Moves the shaper of this source to the front.
bool findKept(const Source& source) {
  for (BlobSource** link = &kept; *link; link = &(*link)->next) {
    BlobSource* found = *link;
    if (found->style != source.style || strcmp(found->path, source.path) != 0) continue;
    *link = found->next;
    found->next = kept;
    kept = found;
    return true;
  }
  return false;
}

// The copied statistics end before a font file opens.
__attribute__((noinline)) uint32_t failedAllocations() { return ComplexShaper::memoryStats().failures; }

// The copied statistics end before the font file opens.
__attribute__((noinline)) bool fitsHeap(const uint32_t length) {
  return length <= ComplexShaper::memoryStats().maxHeapSource;
}

// On a tight heap each text builds its own shaper, so the line is limited to
// one per table here.
void reportRefused(const uint32_t key, const uint32_t length) {
  static uint32_t reported = 0;
  if (reported == key) return;
  reported = key;
  LOG_ERR("SDCF", "%u-byte shaping data fits neither the heap nor a flash cache here; text is not shaped",
          static_cast<unsigned>(length));
}

struct BlobFile {
  HalFile file;
  uint32_t base;
};

bool readChunk(void* context, const uint32_t offset, uint8_t* bytes, const uint32_t length) {
  auto& source = *static_cast<BlobFile*>(context);
  return source.file.seek(source.base + offset) && source.file.read(bytes, length) == static_cast<int>(length);
}

// Boards without PSRAM map the table from internal flash. FlashBlobCache
// copies it there on first use. The file closes before the shaper reads it.
__attribute__((noinline)) const uint8_t* mapBlob(const BlobSource& source) {
  if (!FlashBlobCache::canHold(source.key, source.length)) return nullptr;
  // Without a small free block the mapping fails, and ESP-IDF prints that from
  // a depth that the render stack has no room for. Fail here instead.
  if (ESP.getMaxAllocHeap() < 256) return nullptr;
  BlobFile input{{}, source.offset};
  if (!Storage.openFontFile(source.path, input.file)) return nullptr;
  return FlashBlobCache::acquire(source.key, source.length, readChunk, &input);
}

bool loadBlob(void* context, ComplexShaper::Blob* out) {
  auto& source = *static_cast<BlobSource*>(context);
  if (const uint8_t* mapped = mapBlob(source)) {
    *out = {mapped, source.length, &FlashBlobCache::release};
    return true;
  }
  if (!fitsHeap(source.length)) {
    if (FlashBlobCache::canHold(source.key, source.length)) {
      ComplexShaper::noteSourceUnavailable();  // The flash copy may succeed later.
    } else {
      reportRefused(source.key, source.length);
    }
    return false;
  }
  auto* data = static_cast<uint8_t*>(ComplexShaper::allocate(source.length));
  if (!data) return false;
  HalFile file;
  if (!Storage.openFontFile(source.path, file) || !file.seek(source.offset) ||
      file.read(data, source.length) != static_cast<int>(source.length)) {
    ComplexShaper::deallocate(data);
    ComplexShaper::noteSourceUnavailable();
    return false;
  }
  *out = {data, source.length, nullptr};
  return true;
}

uint32_t little32(const uint8_t* bytes) {
  uint32_t value;
  memcpy(&value, bytes, sizeof(value));
  return value;
}

// Finds the shaping table of a card font and adds its shaper. The file and
// its header end before the shaper loads the table.
__attribute__((noinline)) bool selectSource(const Source& source) {
  HalFile file;
  if (!Storage.openFontFile(source.path, file)) return false;
  uint8_t header[32];
  if (file.read(header, sizeof(header)) != sizeof(header) || memcmp(header, "CPFONT\0\0", 8) != 0 || header[8] != 4 ||
      header[9] || header[12] > 4)
    return false;
  const auto styles = header[12];
  for (unsigned i = 0; i < styles; ++i) {
    if (file.read(header, sizeof(header)) != sizeof(header)) return false;
    if (header[0] != source.style) continue;
    const uint32_t offset = little32(header + 28);
    const size_t size = file.size();
    if (!offset || offset > size || size - offset < 20 || !file.seek(offset) || file.read(header, 20) != 20 ||
        memcmp(header, "CPSH\x02\x00", 6))
      return false;
    const uint32_t scale = little32(header + 8);
    const uint32_t length = little32(header + 12);
    const uint32_t key = little32(header + 16) | 1u;
    if (!scale || !length || length > size - offset - 20 || strlen(source.path) >= sizeof(BlobSource::path))
      return false;
    file.close();
    if (!FlashBlobCache::canHold(key, length) && !fitsHeap(length)) {
      reportRefused(key, length);
      return false;
    }
    auto* added = new (std::nothrow) BlobSource();
    if (!added) {
      dropKept(&kept);
      added = new (std::nothrow) BlobSource();
    }
    if (!added) return false;
    memcpy(added->path, source.path, strlen(source.path) + 1);
    added->style = source.style;
    added->offset = offset + 20;
    added->length = length;
    added->key = key;
    added->shaper.setBlobSource(loadBlob, added, key);
    added->shaper.setScale(scale);
    added->next = kept;
    kept = added;
    BlobSource** last = &kept;
    // cppcheck-suppress knownConditionTrueFalse // Only the first link is known to be set.
    for (unsigned n = 0; n < kMaxKept && *last; ++n) last = &(*last)->next;
    dropKept(last);
    return true;
  }
  return false;
}

bool shapeBitmap(const Source& source, const char* text, std::string& out) {
  std::lock_guard<std::recursive_mutex> lock(ComplexShaper::mutex());
  const bool added = !findKept(source);
  if (added && !selectSource(source)) return false;
  const uint32_t failures = failedAllocations();
  bool shaped = kept->shaper.shape(text, out);
  if (!shaped && (failedAllocations() != failures || kept->shaper.waitsForRetry()) &&
      (kept->next || (!added && !depth))) {
    // Memory is short. Free what is kept and try again with this font alone.
    dropKept(&kept);
    if (!selectSource(source)) return false;
    shaped = kept->shaper.shape(text, out);
  }
  trimKept();
  return shaped;
}

#if CROSSPOINT_VECTOR_FONTS
uint8_t* loadTable(void* context, uint32_t tag, uint32_t* length) {
  const auto& source = *static_cast<const XpFtSource*>(context);
  auto read = [&](uint32_t offset, uint8_t* dest, uint32_t count) {
    if (offset > source.size || count > source.size - offset) return false;
    if (offset <= source.length && count <= source.length - offset) {
      memcpy(dest, source.data + offset, count);
      return true;
    }
    auto* file = static_cast<HalFile*>(source.file);
    if (file && file->seek(offset) && file->read(dest, count) == static_cast<int>(count)) return true;
    ComplexShaper::noteSourceUnavailable();
    return false;
  };
  uint8_t bytes[16];
  if (!read(0, bytes, 12)) return nullptr;
  uint32_t base = 0;
  if (ot::Table(bytes, 12).u32(0) == ot::tag("ttcf")) {
    if (!read(12, bytes, 4)) return nullptr;
    base = ot::Table(bytes, 4).u32(0);
    if (!read(base, bytes, 12)) return nullptr;
  }
  const auto count = ot::Table(bytes, 12).u16(4);
  if (count > 256 || count > (source.size - base - 12) / 16) return nullptr;
  for (unsigned i = 0; i < count; ++i) {
    if (!read(base + 12 + i * 16, bytes, 16)) return nullptr;
    const ot::Table entry(bytes, 16);
    if (entry.u32(0) != tag) continue;
    const uint32_t size = entry.u32(12);
    if (!size || size > ComplexShaper::memoryStats().budget) return nullptr;
    auto* table = static_cast<uint8_t*>(ComplexShaper::allocate(size));
    if (!table) return nullptr;
    if (!read(entry.u32(8), table, size)) {
      ComplexShaper::deallocate(table);
      return nullptr;
    }
    *length = size;
    return table;
  }
  return nullptr;
}
#endif

// Copy a text and replace its token code points, which have no glyph. Keep
// this edit out of the frame that opens a font file.
__attribute__((noinline)) std::string copyText(const char* bytes, const size_t length) {
  std::string text(bytes, length);
  for (size_t i = 0; i < text.size(); ++i) {
    if (static_cast<uint8_t>(text[i]) < 0xf3) continue;
    const auto* begin = reinterpret_cast<const uint8_t*>(text.c_str() + i);
    auto* cursor = begin;
    if (shaping::inTokenPlanes(utf8NextCodepoint(&cursor))) text.replace(i, cursor - begin, "\xef\xbf\xbd");
  }
  return text;
}

__attribute__((noinline)) void takeText(std::string& out, std::string& text) { out.swap(text); }
}  // namespace

// The Rust visual run lends aligned storage and destroys the result after its callback.
extern "C" const char* xp_native_shape(void* storage, Source* source, const char* bytes, size_t length, size_t* size) {
  static_assert(sizeof(std::string) <= 8 * sizeof(uintptr_t) && alignof(std::string) <= alignof(uintptr_t));
  auto& output = *new (storage) std::string();
  std::string text = copyText(bytes, length);
  bool shaped = false;
  if (indic::containsIndic(text.c_str())) {
    if (source->path) shaped = shapeBitmap(*source, text.c_str(), output);
#if CROSSPOINT_VECTOR_FONTS
    if (source->scale) {
      ComplexShaper shaper;
      shaper.setTableSource(loadTable, &source->vector);
      shaper.setScale(source->scale);
      shaped = shaper.shape(text.c_str(), output);
    }
#endif
    if (!shaped) shaped = indicReorderForDisplay(text.c_str(), output);
  }
  if (!shaped) takeText(output, text);
  *size = output.size();
  return output.c_str();
}

extern "C" void xp_native_shape_drop(void* storage) { std::destroy_at(static_cast<std::string*>(storage)); }

extern "C" void xp_native_shape_language(const char* bcp47) { ComplexShaper::setDocumentLanguage(bcp47); }

extern "C" void xp_native_shape_scope(bool begin) {
  std::lock_guard<std::recursive_mutex> lock(ComplexShaper::mutex());
  if (begin) {
    ++depth;
  } else {
    --depth;
    trimKept();
  }
}

// Frees every shaper with its tables, plans and shaped runs. The next text
// builds what it needs. A font file must not change before this call.
extern "C" void xp_native_shape_release() {
  std::lock_guard<std::recursive_mutex> lock(ComplexShaper::mutex());
  dropKept(&kept);
}
