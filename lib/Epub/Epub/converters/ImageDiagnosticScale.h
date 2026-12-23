#pragma once

#include <cstdint>

// The digits of printf("%.2f") for a finite scale below 2^32, without a floating-point conversion. Print it with
// "%s%u.%02u". BoundedLog has no %f, and newlib's conversion needs 2 KiB of stack below an image decoder.
struct ImageDiagnosticScale {
  const char* sign;
  unsigned whole;
  unsigned cents;

  explicit constexpr ImageDiagnosticScale(uint32_t bits) : sign(bits >> 31 ? "-" : ""), whole(0), cents(0) {
    const uint32_t field = bits >> 23 & 255;
    const uint32_t mantissa = (bits & 0x7fffff) | (field ? 0x800000 : 0);
    // The value is mantissa * 2^-shift.
    const int shift = 150 - static_cast<int>(field ? field : 1);
    uint64_t hundredths = uint64_t{mantissa} * 100;
    if (shift <= 0) {
      hundredths <<= -shift;
    } else if (shift > 32) {
      hundredths = 0;  // Below 2^31 / 2^33, less than half a hundredth.
    } else {
      const uint64_t half = uint64_t{1} << (shift - 1);
      const uint64_t rest = hundredths & (2 * half - 1);
      hundredths >>= shift;
      // printf rounds an exact tie to the even digit.
      if (rest > half || (rest == half && (hundredths & 1))) ++hundredths;
    }
    whole = static_cast<unsigned>(hundredths / 100);
    cents = static_cast<unsigned>(hundredths % 100);
  }
};
