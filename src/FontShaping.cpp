// What the Rust shaper (rust/crates/xp-ffi/src/font_shape.rs) needs from native code: its lock,
// the flash copies of shaping tables, and its log lines. Nothing here calls back.
#include <Arduino.h>
#include <FlashBlobCache.h>
#include <HalStorage.h>
#include <Logging.h>

#include <mutex>

namespace {
// Shaping and the font file opens below it hold this lock, on both tasks in this order.
std::recursive_mutex& shapingMutex() {
  static std::recursive_mutex mutex;
  return mutex;
}

struct BlobFile {
  HalFile file;
  uint32_t base;
};

bool readChunk(void* context, const uint32_t offset, uint8_t* bytes, const uint32_t length) {
  auto& source = *static_cast<BlobFile*>(context);
  return source.file.seek(source.base + offset) && source.file.read(bytes, length) == static_cast<int>(length);
}
}  // namespace

extern "C" void xp_native_shape_lock(const bool take) {
  if (take) {
    shapingMutex().lock();
  } else {
    shapingMutex().unlock();
  }
}

extern "C" bool xp_native_shape_can_map(const uint32_t key, const uint32_t length) {
  return FlashBlobCache::canHold(key, length);
}

// Boards without PSRAM map the table from internal flash. FlashBlobCache
// copies it there on first use. The file closes before the shaper reads it.
extern "C" const uint8_t* xp_native_shape_map(const char* path, const uint32_t offset, const uint32_t key,
                                              const uint32_t length) {
  // Without a small free block the mapping fails, and ESP-IDF prints that from
  // a depth that the render stack has no room for. Fail here instead.
  if (ESP.getMaxAllocHeap() < 256) return nullptr;
  BlobFile input{{}, offset};
  if (!Storage.openFontFile(path, input.file)) return nullptr;
  return FlashBlobCache::acquire(key, length, readChunk, &input);
}

extern "C" void xp_native_shape_unmap(const uint8_t* data) { FlashBlobCache::release(const_cast<uint8_t*>(data)); }

// The events of xp_shape::host::Event.
extern "C" void xp_native_shape_log(const uint32_t event, const uint32_t* values) {
  const auto value = [values](const unsigned i) { return static_cast<unsigned>(values[i]); };
  switch (event) {
    case 0:
      LOG_DBG("SHAPE", "Face ready at %u/64 ppem: %u glyphs, shared by %u, %u bytes in use", value(0), value(1),
              value(2), value(3));
      break;
    case 1:
      LOG_ERR("SHAPE", "Shaping source unusable; shaping disabled for this face");
      break;
    case 2:
      LOG_ERR("SHAPE", "Allocation of %u bytes refused (in use %u / %u, heap free %u, max block %u)", value(0),
              value(1), value(2), value(3), value(4));
      break;
    case 3:
      LOG_ERR("SHAPE", "Font lookups nest deeper than %u levels; text is not shaped", value(0));
      break;
    case 4:
      LOG_ERR("SDCF", "%u-byte shaping data fits neither the heap nor a flash cache here; text is not shaped",
              value(0));
      break;
  }
}
