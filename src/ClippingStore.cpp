#include "ClippingStore.h"

#include <HalStorage.h>
#include <Memory.h>
#include <esp_random.h>
#include <xp_clippings.h>

#include <cstring>
#include <ctime>

namespace {
XpAppText clippingSpan(std::string_view text) { return {reinterpret_cast<const uint8_t*>(text.data()), text.size()}; }
}  // namespace

bool ClippingStoreFacade::deleteForFilePath(const std::string& path, const std::string& kind) {
  return xp_clippings_p17_p18_delete_for_path(clippingSpan(path), clippingSpan(kind));
}

const XpClippingPhysical CLIPPING_PHYSICAL{
    .open = [](XpAppText path, XpClippingOpenMode mode) -> void* {
      const char* name = path.len ? reinterpret_cast<const char*>(path.data) : "";
      int flags = 0;
      switch (mode) {
        case XP_CLIPPING_OPEN_READ:
          break;
        case XP_CLIPPING_OPEN_REWRITE:
          flags = O_WRONLY | O_CREAT | O_TRUNC;
          break;
        case XP_CLIPPING_OPEN_APPEND:
          flags = O_WRONLY | O_CREAT | O_APPEND;
          break;
        case XP_CLIPPING_OPEN_READ_WRITE:
          flags = O_RDWR;
          break;
      }
      auto file = makeUniqueNoThrow<HalFile>();
      if (!file) return nullptr;
      *file = Storage.open(name, flags);
      return *file ? file.release() : nullptr;
    },
    .seek_relative = [](void* file, uint32_t offset) -> uint8_t {
      return static_cast<HalFile*>(file)->seekCur(offset);
    },
    .available = [](void* file) -> int32_t { return static_cast<HalFile*>(file)->available(); },
    .truncate = [](void* file, uint32_t size) -> uint8_t { return static_cast<HalFile*>(file)->truncate(size); },
    .is_directory = [](void* file) -> uint8_t { return static_cast<HalFile*>(file)->isDirectory(); },
    .next = [](void* directory, uint8_t* failed) -> void* {
      *failed = 0;
      auto entry = static_cast<HalFile*>(directory)->openNextFile();
      if (!entry) return nullptr;
      auto file = makeUniqueNoThrow<HalFile>();
      if (!file) {
        *failed = 1;
        return nullptr;
      }
      *file = std::move(entry);
      return file.release();
    },
    .name = [](void* file, uint8_t* out, uint32_t capacity) -> uint32_t {
      return static_cast<HalFile*>(file)->getName(reinterpret_cast<char*>(out), capacity);
    },
    .epoch_seconds = []() -> int64_t { return time(nullptr); },
    .random = [](uint8_t* out, uint32_t size) { esp_fill_random(out, size); },
    .identity = [](void* raw, uint32_t* time) -> uint64_t {
      auto& file = *static_cast<HalFile*>(raw);
      *time = file.modificationTime();
      return file.fileSize64();
    },
};
