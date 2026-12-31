#pragma once
#include <algorithm>
#include <cstddef>
#include <cstdint>

void check(bool ok, const char* name);

// A partial read at EOF is valid. A short transfer before EOF or a seek
// that lands elsewhere can otherwise look like an ordinary damaged book.
inline void checkRead(uint64_t size, uint64_t start, size_t requested, int received) {
  check(start <= size && received >= 0 && uint64_t(received) == std::min<uint64_t>(requested, size - start),
        "short file read");
}
inline void checkSeek(uint64_t requested, uint64_t position) { check(position == requested, "file seek offset"); }

template <class Rect, class Area>
void checkRectangle(const Rect& rect, const Area& safe) {
  check(rect.x == safe.x && rect.y == safe.y && rect.w == safe.width && rect.h == safe.height, "XTC safe rectangle");
}
