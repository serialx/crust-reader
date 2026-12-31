// X3 partitions.csv, spiffs. One cold boot per process. Trivial static storage
// remains valid when the font owner releases its last mappings during shutdown.
#include <FlashBlobCache.h>

#include <array>
#include <cstring>

#include "boot.h"

namespace FlashBlobCache::backend {
namespace {
constexpr uint32_t size = 0x360000;
constinit std::array<uint8_t, size> bytes{};
constinit bool initialized = false;
// Each live mapping reserves one complete cache slot.
constinit std::array<uint32_t, size / MAX_BLOB_BYTES> offsets{};

bool inside(uint32_t offset, uint32_t length) { return offset <= size && length <= size - offset; }

bool writable(uint32_t offset, uint32_t length) {
  if (!inside(offset, length)) return false;
  for (auto start : offsets) {
    if (start && start < offset + length && offset < start + MAX_BLOB_BYTES) return false;
  }
  return true;
}
}  // namespace

bool open(uint32_t* capacity) {
  if (!initialized) {
    bytes.fill(0xff);
    initialized = true;
  }
  *capacity = size;
  return true;
}
bool read(uint32_t offset, void* out, uint32_t length) {
  if (!inside(offset, length)) return false;
  std::memcpy(out, bytes.data() + offset, length);
  return true;
}
bool erase(uint32_t offset, uint32_t length) {
  if (offset % 4096 || length % 4096 || !writable(offset, length)) return false;
  std::memset(bytes.data() + offset, 0xff, length);
  return true;
}
bool write(uint32_t offset, const void* in, uint32_t length) {
  if (!writable(offset, length)) return false;
  for (uint32_t i = 0; i < length; ++i) bytes[offset + i] &= static_cast<const uint8_t*>(in)[i];
  return true;
}
const uint8_t* map(uint32_t offset, uint32_t length, uint32_t* handle) {
  if (!offset || offset % MAX_BLOB_BYTES || !length || length > MAX_BLOB_BYTES || !inside(offset, length))
    return nullptr;
  for (uint32_t i = 0; i < offsets.size(); ++i) {
    if (offsets[i]) continue;
    offsets[i] = offset;
    *handle = i + 1;
    std::printf("shape map %u\n", *handle);
    return bytes.data() + offset;
  }
  return nullptr;
}
void unmap(uint32_t handle) {
  check(handle && handle <= offsets.size() && offsets[handle - 1], "invalid shaping flash handle");
  offsets[handle - 1] = 0;
  std::printf("shape unmap %u\n", handle);
}
}  // namespace FlashBlobCache::backend
