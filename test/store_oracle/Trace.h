#pragma once

#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <mutex>
#include <string_view>

// Per fork. Never allocate while measuring, even at the terminal operator new refusal.
namespace ordered {
enum Kind : uint32_t {
  Construct = 1,
  Reserve,
  Append,
  New,
  Delete,
  Malloc,
  Aligned,
  Realloc,
  Free,
  Lock,
  Unlock,
  Io,
  Field,
  VectorReserve,
  Capacity,
  Row,
  Resize,
  Push,
  Start,
  Done,
  Home,
// Separate executables. Preserve the event numbers of both original captures.
#ifdef KO_LIFETIME
  Snapshot,
  Clear,
  Copy,
#else
  Copy,
  View,
  Snapshot,
#endif
  InitDocument,
  DestroyDocument,
  ReadPath,
  WritePath,
  Scratch,
  Mac,
  Key,
  Encode,
  Query,
  Decode,
  Resized,
  Finish
};
struct Event {
  uint32_t kind, ordinal, a, b, c, d;
};
inline FILE* stream;
inline bool active;
inline bool rowCase;
inline bool stateCase;
inline void (*inside)();
inline Event events[65536];
inline uint32_t count;
inline uint32_t word(size_t n) {
  if (n != SIZE_MAX && n > UINT32_MAX) std::abort();
  return static_cast<uint32_t>(n);
}
inline void emit(Kind kind, size_t ordinal, size_t a = 0, size_t b = 0, size_t c = 0, size_t d = 0) {
  if (!active) return;
  if (count == sizeof(events) / sizeof(*events)) std::abort();
  events[count++] = {kind, word(ordinal), word(a), word(b), word(c), word(d)};
}
inline bool leaves;
inline void leaf(Kind kind, size_t a = 0, size_t b = 0, size_t c = 0, size_t d = 0) {
  if (leaves) emit(kind, a, b, c, d);
}
inline void begin() {
  count = 0;
  active = stream != nullptr;
}
inline void finish() {
  if (!active) return;
  active = false;
  if (fwrite(&count, sizeof(count), 1, stream) != 1 || fwrite(events, sizeof(Event), count, stream) != count ||
      fflush(stream))
    std::_Exit(6);
}
// Only static schema identifiers and SDK operation names enter this function.
inline uint32_t tag(std::string_view name) {
  uint32_t id = 2166136261u;
  for (unsigned char b : name) id = (id ^ b) * 16777619u;
  return id;
}
inline void io(std::string_view action, std::string_view path, size_t size, bool ok) {
  auto file = [](std::string_view s) { return s.ends_with(".tmp") ? 1 : s.ends_with(".bak") ? 2 : 0; };
  const auto split = path.find(' ');
  emit(Io, tag(action), file(path.substr(0, split)), split == path.npos ? 0 : file(path.substr(split + 1)), size, ok);
}
template <unsigned Id>
struct Mutex : std::mutex {
  void lock() {
    std::mutex::lock();
    emit(Lock, Id);
    if (inside) inside();
  }
  void unlock() {
    emit(Unlock, Id);
    std::mutex::unlock();
  }
};
template <class Container>
void reserve(Container& rows, size_t n) {
  emit(VectorReserve, 0, n, rows.size(), rows.capacity(), sizeof(typename Container::value_type));
  rows.reserve(n);
  emit(Capacity, 0, rows.size(), rows.capacity());
}
template <class Container, class Value>
void push(Container& rows, Value&& value) {
  emit(Push, 0, rows.size(), rows.capacity());
  rows.push_back(std::forward<Value>(value));
  emit(Capacity, 0, rows.size(), rows.capacity());
}
void allocated(Kind kind, size_t ordinal, size_t n, const void* p, size_t alignment = 0);
void released(Kind kind, const void* p);
}  // namespace ordered

// Used by the host asset allocator as well as the Rust global allocator.
extern "C" {
void* heap_caps_malloc(size_t, uint32_t);
void* heap_caps_realloc(void*, size_t, uint32_t);
void heap_caps_free(void*);
}
