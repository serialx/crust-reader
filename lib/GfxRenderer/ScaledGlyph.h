#pragma once

#include <algorithm>
#include <cstdint>

// Only the reference rasteriser uses this glyph downscaling rule.
namespace scaledGlyph {

// Source pixels [begin, end) that destination pixel dst covers along one axis of length
// srcLen, scaled by scaleNum/scaleDen <= 1.
struct SrcSpan {
  int begin;
  int end;
};

constexpr SrcSpan srcSpan(const int dst, const int srcLen, const int scaleNum, const int scaleDen) {
  const int begin = dst * scaleDen / scaleNum;
  const int end = std::min(srcLen, std::max(begin + 1, ((dst + 1) * scaleDen + scaleNum - 1) / scaleNum));
  return {begin, end};
}

// 2bpp level (0 white .. 3 black) of destination pixel (dstX, dstY) of a srcW-wide glyph
// scaled by scaleNum/scaleDen <= 1. rows is srcSpan(dstY, srcH, ...), computed once per
// destination row. Each source pixel counts by the part of it the destination pixel
// covers, so strokes keep their weight; the mean is rounded. sample(x, y) returns the
// source level 0..3.
template <typename Sample>
inline int downscaledLevel(const Sample& sample, const int srcW, const SrcSpan rows, const int dstX, const int dstY,
                           const int scaleNum, const int scaleDen) {
  const SrcSpan cols = srcSpan(dstX, srcW, scaleNum, scaleDen);
  int coverage = 0;
  for (int y = rows.begin; y < rows.end; y++) {
    const int wy = std::min((y + 1) * scaleNum, (dstY + 1) * scaleDen) - std::max(y * scaleNum, dstY * scaleDen);
    for (int x = cols.begin; x < cols.end; x++) {
      const int wx = std::min((x + 1) * scaleNum, (dstX + 1) * scaleDen) - std::max(x * scaleNum, dstX * scaleDen);
      coverage += sample(x, y) * wx * wy;
    }
  }
  const int area = scaleDen * scaleDen;  // full weight of one destination pixel
  return (2 * coverage + area) / (2 * area);
}

}  // namespace scaledGlyph
