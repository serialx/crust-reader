// The two functions of lib/Utf8 that the reference shaper calls, for programs that do not link
// the Rust firmware library behind lib/Utf8/Utf8.cpp.
#include <Utf8.h>

#include <cstdint>
#include <string>

// xp_core::utf8::next on a NUL-terminated text: NUL gives 0 and does not advance.
uint32_t utf8NextCodepoint(const unsigned char** string) {
  const unsigned char* p = *string;
  const unsigned lead = p[0];
  if (lead < 0x80) {
    *string += lead != 0;
    return lead;
  }
  const int count = lead >= 0xF8 ? 1 : lead >= 0xF0 ? 4 : lead >= 0xE0 ? 3 : lead >= 0xC0 ? 2 : 1;
  if (count == 1) {
    *string += 1;
    return 0xFFFD;
  }
  uint32_t cp = lead & ((1u << (7 - count)) - 1);
  for (int i = 1; i < count; i++) {
    if ((p[i] & 0xC0) != 0x80) {
      *string += i;
      return 0xFFFD;
    }
    cp = (cp << 6) | (p[i] & 0x3F);
  }
  constexpr uint32_t MINIMUM[] = {0, 0, 0x80, 0x800, 0x10000};
  const bool valid = cp >= MINIMUM[count] && !(cp >= 0xD800 && cp <= 0xDFFF) && cp <= 0x10FFFF;
  *string += valid ? count : 1;
  return valid ? cp : 0xFFFD;
}

// What xp_core::utf8::encode writes. Only characters of three bytes and tokens come here.
void utf8AppendCodepoint(const uint32_t cp, std::string& out) {
  if (cp < 0x10000) {
    out += static_cast<char>(0xE0 | (cp >> 12));
  } else {
    out += static_cast<char>(0xF0 | (cp >> 18));
    out += static_cast<char>(0x80 | ((cp >> 12) & 0x3F));
  }
  out += static_cast<char>(0x80 | ((cp >> 6) & 0x3F));
  out += static_cast<char>(0x80 | (cp & 0x3F));
}
