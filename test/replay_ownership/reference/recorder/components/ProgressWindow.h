#pragma once

#include <cstdint>

namespace ProgressWindow {
// A zero digest means that no window was recorded. Popups own the slot until replaced.
template <typename Source, typename Receipt>
uint32_t previous(const Source* shown, const Receipt& receipt) {
  if (shown != &receipt.source || receipt.popups[0].kind != decltype(receipt.popups[0].kind)::Empty) return 0;
  return receipt.popupOrOutsideDigest;
}

template <typename Rect, typename Paint>
uint32_t outside(const Rect& window, int stride, int height, int rows, Paint paint) {
  if (!window.valid || rows <= 0 || height % rows != 0) return 0;
  uint32_t hash = 2166136261u;
  const auto mix = [&](uint32_t value) { hash = (hash ^ value) * 16777619u; };
  mix(window.x);
  mix(window.y);
  mix(window.w);
  mix(window.h);
  const int left = window.x / 8;
  const int right = (window.x + window.w) / 8;
  // Finish on the first strip. The installed source sends it without repainting.
  for (int first = height - rows; first >= 0; first -= rows) {
    const auto* data = paint(first, rows);
    if (!data) return 0;
    for (int y = first; y < first + rows; ++y, data += stride) {
      const bool inside = y >= window.y && y < window.y + window.h;
      for (int i = 0; i < (inside ? left : stride); ++i) mix(data[i]);
      if (inside)
        for (int i = right; i < stride; ++i) mix(data[i]);
    }
  }
  return hash;
}
}  // namespace ProgressWindow
