#pragma once
#include <HalMemory.h>

#include <memory>
#include <new>

template <class T>
  requires(!std::is_array_v<T>)
std::unique_ptr<T> makeUniqueNoThrow() {
  probe::mark('C', sizeof(T));
  if (probe::failClient == sizeof(T)) return {};
  return std::unique_ptr<T>(new (std::nothrow) T);
}
template <class T>
  requires std::is_unbounded_array_v<T>
std::unique_ptr<T> makeUniqueNoThrow(size_t n) {
  probe::mark('B', n);
  if (probe::failClient == n) return {};
  return std::unique_ptr<T>(new (std::nothrow) std::remove_extent_t<T>[n]);
}
