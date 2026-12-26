#pragma once
#include <HalStorage.h>

#include <memory>

template <class T, class... Args>
std::enable_if_t<!std::is_array_v<T>, std::unique_ptr<T>> makeUniqueNoThrow(Args&&... args) {
  if (fail("object", sizeof(T))) return {};
  return std::unique_ptr<T>(new (std::nothrow) T(std::forward<Args>(args)...));
}
template <class T>
std::enable_if_t<std::is_array_v<T>, std::unique_ptr<T>> makeUniqueNoThrow(size_t n) {
  if (fail("array", sizeof(std::remove_extent_t<T>) * n)) return {};
  return std::unique_ptr<T>(new (std::nothrow) std::remove_extent_t<T>[n]());
}

// Observe the ordinary array release while the selected payload is still live.
// This empty deleter preserves both the allocation and the unique_ptr size.
struct DefinitionRelease : std::default_delete<char[]> {
  static inline const char* watched = nullptr;
  DefinitionRelease() = default;
  DefinitionRelease(std::default_delete<char[]>) {}
  void operator()(char* data) const {
    if (data == watched) {
      puts("release definition");
      watched = nullptr;
    }
    std::default_delete<char[]>::operator()(data);
  }
};
static_assert(sizeof(std::unique_ptr<char[], DefinitionRelease>) == sizeof(char*));
