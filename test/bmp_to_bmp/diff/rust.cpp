#include "../OwnedBitmap.h"
#define DIFF_BITMAP OwnedBitmap
//
#include "side.inc"

namespace {
bool convert(HalFile& file, Print& out, bool crop, bool original) {
  return xp_test_bitmap_convert(&file, trace.panelHeight, trace.panelWidth, crop,
                                original ? g_panelGrayLevels : nullptr, &out,
                                [](void* out, const uint8_t* bytes, size_t count) {
                                  if (!bytes) {
                                    trace.put('P');
                                    return true;
                                  }
                                  return static_cast<Print*>(out)->write(bytes, count) == count;
                                });
}
}  // namespace
const Side RUST{run, speed, convertCase};
