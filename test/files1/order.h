// J5A default, XP_FILES_PHYSICAL[8] at 0x4208020e. Replay the linked pointer
// operations, including which equal element moves. Never call host std::sort.
#pragma once
#include <cstddef>

namespace board {
using Row = const char*;
using Less = bool (*)(Row, Row);
inline unsigned fallbacks = 0;

// 0x4207ff5a. Move the hole all the way down (right on ties), then push up.
inline void adjust(Row* rows, int top, int n, Row value, Less less) {
  int hole = top;
  while (2 * hole + 1 < n) {
    int child = 2 * hole + 1;
    if (child + 1 < n && !less(rows[child + 1], rows[child])) ++child;
    rows[hole] = rows[child];
    hole = child;
  }
  while (hole > top && less(rows[(hole - 1) / 2], value)) {
    rows[hole] = rows[(hole - 1) / 2];
    hole = (hole - 1) / 2;
  }
  rows[hole] = value;
}

// 0x420800f0. Right recursion, left tail. 64 bytes is sixteen pointers.
inline void partitions(Row* begin, Row* end, int depth, Less less) {
  while (end - begin > 16) {
    if (!depth--) {
      ++fallbacks;
      int n = end - begin;
      for (int i = n / 2; i-- > 0;) adjust(begin, i, n, begin[i], less);
      while (n > 1) {
        auto value = begin[--n];
        begin[n] = *begin;
        adjust(begin, 0, n, value, less);
      }
      return;
    }
    auto a = begin + 1;
    auto b = begin + (end - begin) / 2;
    auto c = end - 1;
    // 0x4208014c. An all-equal triple takes b.
    auto median =
        less(*a, *b) ? (less(*b, *c) ? b : (less(*a, *c) ? c : a)) : (less(*a, *c) ? a : (less(*b, *c) ? c : b));
    std::swap(*begin, *median);
    auto left = begin + 1;
    auto right = end;
    for (;;) {
      while (less(*left, *begin)) ++left;
      do {
        --right;
      } while (less(*begin, *right));
      if (left >= right) break;
      std::swap(*left++, *right);
    }
    partitions(left, end, depth, less);
    end = left;
  }
}

inline void sort(Row* begin, Row* end, Less less) {
  if (begin == end) return;
  int depth = 0;
  for (auto n = end - begin; n > 1; n /= 2) depth += 2;
  partitions(begin, end, depth, less);
  // 0x4207fede then 0x4207fea4. Equal values never shift.
  for (auto p = begin + 1; p != end; ++p) {
    auto value = *p;
    auto hole = p;
    while (hole != begin && less(value, hole[-1])) {
      *hole = hole[-1];
      --hole;
    }
    *hole = value;
  }
}
}  // namespace board
