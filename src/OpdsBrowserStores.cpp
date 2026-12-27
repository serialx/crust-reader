// std::string has an address-sensitive short representation. Keep construction,
// allocation, relocation and destruction in the original allocation domain.
// The caller owns the block and supplies counts in strings, at most 8 x 8.
#include <Arduino.h>
#include <Logging.h>
#include <xp_settings.h>

#include <memory>
#include <mutex>
#include <string>

namespace {
using Text = std::string;
static_assert(sizeof(Text) <= 6 * sizeof(uintptr_t) && alignof(Text) <= alignof(uintptr_t));

std::mutex& fileMutex(uint32_t kind) {
  if (kind == XP_STOREKIND_OPDS) {
    static std::mutex servers;
    return servers;
  }
  if (kind == XP_STOREKIND_TOKENS) {
    static std::mutex tokens;
    return tokens;
  }
  static std::mutex hashes;
  return hashes;
}
}  // namespace

extern "C" {
void xp_credential_lock(uint32_t kind, bool take) {
  auto& mutex = fileMutex(kind);
  if (take)
    mutex.lock();
  else
    mutex.unlock();
}
void xp_credential_loaded(uint32_t kind, size_t n, bool resave) {
  if (kind == XP_STOREKIND_OPDS) {
    LOG_DBG("OPS", "Loaded %zu OPDS servers from file", n);
    if (resave) LOG_DBG("OPS", "Resaving JSON with obfuscated passwords");
  } else if (kind == XP_STOREKIND_TOKENS) {
    LOG_DBG("OPDSTOK", "Loaded %zu OPDS token entries", n);
  } else {
    LOG_DBG("LCPPASS", "Loaded %zu LCP passphrase entries", n);
  }
}
// cppcheck-suppress constParameterPointer // Placement new writes to TextPtr from settings.rs.
void xp_strings_init(Text* p, size_t n) {
  for (size_t i = 0; i < n; ++i) new (p + i) Text();
}
void xp_strings_drop(Text* p, size_t n) {
  while (n) std::destroy_at(p + --n);
}
void xp_strings_clear(Text* p, size_t rows, size_t width) {
  // Preserve vector::clear's row destruction order and each row's reverse
  // member order. The host oracle uses libc++, the device uses libstdc++.
#ifdef __GLIBCXX__
  for (size_t i = 0; i < rows; ++i) xp_strings_drop(p + i * width, width);
#else
  xp_strings_drop(p, rows * width);
#endif
}
Text* xp_strings_grow(Text* p, size_t n, size_t oldCapacity, size_t capacity) {
  std::allocator<Text> alloc;
  auto* next = alloc.allocate(capacity);
  if (p) {
    std::uninitialized_move_n(p, n, next);
    xp_strings_drop(p, n);
    alloc.deallocate(p, oldCapacity);
  }
  return next;
}
void xp_strings_move(Text* p, size_t offset, Text* row, size_t width) {
  std::uninitialized_move_n(row, width, p + offset);
}
void xp_strings_erase(Text* p, size_t offset, size_t n, size_t width) {
  std::move(p + offset + width, p + n, p + offset);
  xp_strings_drop(p + n - width, width);
}
Text* xp_strings_at(Text* p, size_t i) { return p + i; }
XpStoreBytes xp_strings_read(const Text* p, size_t i) {
  return {reinterpret_cast<const uint8_t*>(p[i].data()), p[i].size()};
}
void xp_strings_assign(Text* p, size_t i, XpStoreBytes b) {
  p[i].assign(b.len ? reinterpret_cast<const char*>(b.data) : "", b.len);
}
XpStoreBytes xp_credential_encoded(String* encoded, String* temporary, bool ok) {
  *encoded = ok ? std::move(*temporary) : String{};
  return {reinterpret_cast<const uint8_t*>(encoded->c_str()), encoded->length()};
}
}
