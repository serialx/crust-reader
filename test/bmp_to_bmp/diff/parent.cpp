// The C++ reader and converter as they were at 6d07ff598, from ../reference.
// CMake renames its Bitmap to ParentBitmap.
#include "../reference/Bitmap.h"
#include "../reference/BmpToBmpConverter.h"
#define DIFF_BITMAP Bitmap
//
#include "side.inc"

namespace {
bool convert(HalFile& file, Print& out, bool crop, bool original) {
  return BmpToBmpConverter::bmpFileToBmpStream(file, out, crop, original);
}
}  // namespace
const Side PARENT{run, speed, convertCase};
