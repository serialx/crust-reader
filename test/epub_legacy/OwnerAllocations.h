#pragma once

#include <algorithm>
#include <cstddef>
#include <cstdlib>
#include <memory>
#include <utility>

namespace {
struct alignas(std::max_align_t) Header {
  size_t bytes;
};
size_t live, peak, largest, requests, allocations;
bool refuse;
}  // namespace

void* operator new(size_t bytes) {
  auto* h = static_cast<Header*>(std::malloc(sizeof(Header) + bytes));
  if (!h) std::abort();
  h->bytes = bytes;
  ++allocations;
  live += bytes;
  peak = std::max(peak, live);
  largest = std::max(largest, bytes);
  return h + 1;
}
void operator delete(void* p) noexcept {
  if (!p) return;
  auto* h = static_cast<Header*>(p) - 1;
  live -= h->bytes;
  std::free(h);
}
void operator delete(void* p, size_t) noexcept { ::operator delete(p); }

template <class T, class... Args>
static std::unique_ptr<T> reserveOwner(Args&&... args) {
  ++requests;
  return refuse ? nullptr : std::make_unique<T>(std::forward<Args>(args)...);
}
