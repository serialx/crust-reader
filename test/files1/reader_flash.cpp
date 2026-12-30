// The stub cache tests cannot catch a Mac flash backend that allows a write
// or erase over a live mapping, corrupting the glyphs of a valid Reader row.
#include <FlashBlobCache.h>
#include <Fnv1a.h>

#include <cassert>
#include <cstdlib>
#include <cstring>

void check(bool ok, const char*) {
  if (!ok) std::abort();
}

namespace FlashBlobCache::backend {
bool open(uint32_t*);
bool read(uint32_t, void*, uint32_t);
bool erase(uint32_t, uint32_t);
bool write(uint32_t, const void*, uint32_t);
}  // namespace FlashBlobCache::backend

namespace {
bool copy(void* source, uint32_t offset, uint8_t* out, uint32_t length) {
  if (!source) return false;
  std::memcpy(out, static_cast<uint8_t*>(source) + offset, length);
  return true;
}
}  // namespace

int main() {
  using namespace FlashBlobCache;
  uint32_t capacity = 0;
  assert(backend::open(&capacity) && capacity == 0x360000);
  constexpr auto slot = MAX_BLOB_BYTES;
  uint8_t blob[]{0x0f, 0xf0};
  assert(!backend::write(capacity - 1, blob, 2));
  assert(!backend::erase(slot + 1, 4096));
  assert(backend::write(slot, blob, 1));
  assert(backend::write(slot, blob + 1, 1));
  uint8_t value = 0xff;
  assert(backend::read(slot, &value, 1) && value == 0);
  assert(backend::erase(slot, 4096));
  assert(backend::read(slot, &value, 1) && value == 0xff);

  const auto key = fnv1a::hash(blob, 2) | 1u;
  assert(!canHold(key, slot + 1));
  assert(!acquire(key ^ 4u, 2, copy, nullptr));
  assert(!canHold(key ^ 4u, 2));
  auto data = acquire(key, 2, copy, blob);
  assert(data && std::memcmp(data, blob, 2) == 0);
  assert(!backend::erase(slot, 4096));
  assert(!backend::write(slot + 1, blob, 1));
  release(const_cast<uint8_t*>(data));
  assert(backend::write(slot, blob + 1, 1));
  assert(!acquire(key, 2, copy, nullptr));
  assert(!acquire(key ^ 2u, 2, copy, blob));
}
