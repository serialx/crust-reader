#include <xp_clippings.h>
#include <xp_epub_session.h>

#include "ClippingStore.h"
#include "boot.h"

namespace {
// RustEpubResources.cpp uses std::hash<string_view>. The host libc++ hash
// would address different cache directories. Use the C3 libstdc++ 32-bit
// _Hash_bytes and its default seed, with little-endian words.
uint32_t cacheHash(const uint8_t* bytes, size_t size) {
  constexpr uint32_t m = 0x5bd1e995;
  uint32_t hash = 0xc70f6907 ^ static_cast<uint32_t>(size);
  while (size >= 4) {
    uint32_t word = bytes[0] | uint32_t(bytes[1]) << 8 | uint32_t(bytes[2]) << 16 | uint32_t(bytes[3]) << 24;
    word *= m;
    word ^= word >> 24;
    hash = (hash * m) ^ (word * m);
    bytes += 4;
    size -= 4;
  }
  if (size) {
    for (size_t i = 0; i < size; ++i) hash ^= uint32_t(bytes[i]) << (8 * i);
    hash *= m;
  }
  hash ^= hash >> 13;
  hash *= m;
  return hash ^ (hash >> 15);
}
}  // namespace

void bindFiles(XpEpubLeaves& epub, XpClippingPhysical& clipping) {
  // Chip fixture in test/panel_reference/reader_cache_path.py.
  constexpr uint8_t reader[] = "/Reader.epub";
  check(cacheHash(reader, sizeof(reader) - 1) == 4231706103u, "C3 cache key");
  epub.native_path_hash = [](XpAppText path) -> uint64_t {
    call("epub.native_path_hash");
    return cacheHash(path.data, path.len);
  };
  clipping.open = [](XpAppText path, XpClippingOpenMode mode) {
    call("clipping.open");
    if (mode != XP_CLIPPING_OPEN_READ) unserved("clipping write");
    return CLIPPING_PHYSICAL.open(path, mode);
  };
  clipping.identity = [](void* file, uint32_t* time) {
    call("clipping.identity");
    return CLIPPING_PHYSICAL.identity(file, time);
  };
}
