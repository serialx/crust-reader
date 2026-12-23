// The page decoders log deep on the render stack. Every line must use the
// bounded formatter, and its text must stay the text of the printf formats
// that these lines had before.
#include <GifCommon.h>
#include <ImageDiagnostics.h>
#include <PngDiagnostics.h>

#include <cmath>
#include <cstdarg>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <random>
#include <string>

#include "BoundedLog.h"

namespace {
std::string lines;
int count = 0;
void require(bool condition, const std::string& message) {
  if (condition) return;
  std::fprintf(stderr, "FAIL: %s\n", message.c_str());
  std::exit(1);
}
uint32_t bitsOf(float value) {
  uint32_t bits;
  std::memcpy(&bits, &value, sizeof(bits));
  return bits;
}
__attribute__((format(printf, 1, 2))) std::string text(const char* format, ...) {
  char out[256];
  va_list args;
  va_start(args, format);
  std::vsnprintf(out, sizeof(out), format, args);
  va_end(args);
  return out;
}
void expect(const std::string& expected) {
  require(lines == expected, "expected " + expected + " got " + lines);
  lines.clear();
}
void checkScale(float value) {
  const ImageDiagnosticScale scale{bitsOf(value)};
  char actual[32], expected[32];
  std::snprintf(actual, sizeof(actual), "%s%u.%02u", scale.sign, scale.whole, scale.cents);
  std::snprintf(expected, sizeof(expected), "%.2f", static_cast<double>(value));
  require(!std::strcmp(actual, expected), std::string("scale ") + expected + " printed as " + actual);
}
void scales() {
  for (int visible = 1; visible <= 1200; ++visible)
    for (int target = 1; target <= 800; ++target) checkScale(static_cast<float>(target) / visible);
  // Exact ties: printf rounds them to the even digit.
  for (int eighths = 0; eighths <= 80000; ++eighths) {
    checkScale(eighths / 8.0f);
    checkScale(-eighths / 8.0f);
  }
  std::mt19937 random(23);
  for (int i = 0; i < 1000000; ++i) {
    const uint32_t bits = static_cast<uint32_t>(random());
    float value;
    std::memcpy(&value, &bits, sizeof(value));
    if (std::isfinite(value) && std::fabs(value) < 4294967296.0f) checkScale(value);
  }
}
void texts() {
  const float scale = 0.605f, fine = 1.125f;
  logImageDiagnostic(XP_IMAGE_DIAG_JpegSummary, 1200u | 900u << 15 | 1u << 30, 480u | 360u << 16 | 1u << 31,
                     bitsOf(scale), bitsOf(fine), "cache");
  expect(text("JPEG %dx%d -> %dx%d (scale %.2f, jpegScale 1/%d, fineScale %.2f)%s\n", 1200, 900, 480, 360,
              static_cast<double>(scale), 2, static_cast<double>(fine), " [progressive]"));
  logImageDiagnostic(XP_IMAGE_DIAG_PngSummary, 640u | 480u << 16, 600u | 440u << 16, 320u | 0xffffu << 16,
                     bitsOf(-0.004f), "cache", "", 2, 8);
  expect(text("PNG %dx%d (visible %dx%d) -> %dx%d (scale %.2f), type: %d, bpp: %d\n", 640, 480, 600, 440, 320, -1,
              static_cast<double>(-0.004f), 2, 8));
  for (const auto [a, b] :
       {std::pair{0u, 5u}, {0x80000000u, 7u}, {40000u, 9u}, {0xffffu, 0x7fffffffu}, {32767u, 32767u}}) {
    logPngDiagnostic(XP_PNG_DIAG_FrameDimensions, a, b, 0, 0, 0, 0);
    const auto w = static_cast<int32_t>(a), h = static_cast<int32_t>(b);
    if (w <= 0 || h <= 0)
      expect(text("Invalid %s dimensions: %lldx%lld\n", "PNG", 0LL + w, 0LL + h));
    else if (a > 32767 || b > 32767)
      expect(text("%s dimensions exceed supported limit: %lldx%lld (max %lld per dimension)\n", "PNG", 0LL + a, 0LL + b,
                  32767LL));
    else
      expect(text("%s too large (%lldx%lld = %lld pixels), max supported: %lld pixels\n", "PNG", 0LL + a, 0LL + b,
                  1LL * a * b, 8388608LL));
  }
  HalFile file;
  GifCommon::Source source{file};
  for (const auto [a, b] : {std::pair{0u, 5u}, {40000u, 9u}, {4294967295u, 1u}, {32767u, 32767u}}) {
    GifCommon::Source::diagnostic(&source, XP_GIF_DIAG_FrameDimensions, a, b, 0, 0);
    if (!a || !b)
      expect(text("Invalid %s dimensions: %lldx%lld\n", "GIF", 0LL + a, 0LL + b));
    else if (a > 32767 || b > 32767)
      expect(text("%s dimensions exceed supported limit: %lldx%lld (max %lld per dimension)\n", "GIF", 0LL + a, 0LL + b,
                  32767LL));
    else
      expect(text("%s too large (%lldx%lld = %lld pixels), max supported: %lld pixels\n", "GIF", 0LL + a, 0LL + b,
                  1LL * a * b, 8388608LL));
  }
}
void everyEvent() {
  // logPrintf below rejects a format that would take the newlib path.
  HalFile file;
  for (uint32_t event = 0; event < 256; ++event)
    for (const uint32_t a : {0u, 1u, 2u, 40000u})
      for (const bool flag : {false, true}) {
        logImageDiagnostic(event, a, 1, 1, 1, "cache", "path", 0, 8);
        logPngDiagnostic(event, a, 1, 1, 1, 1, 1, "path");
        GifCommon::Source source{file};
        source.bmp = source.seekFailed = source.animated = flag;
        GifCommon::Source::diagnostic(&source, event, a, 1, 1, 1);
      }
  require(count > 200, "too few diagnostics ran");
}
// A picture read from the book has a size but no open file.
void closedInput() {
  lines.clear();
  HalFile file{.open = false};
  GifCommon::Source source{file};
  source.path = "a.gif";
  source.inputSize = 60;
  for (const uint32_t end : {50u, 49u}) {
    GifCommon::Source::diagnostic(&source, XP_GIF_DIAG_FrameEnd, end, 0, 0, 0);
    expect(end == 50 ? ""
                     : "Warning: Unsupported feature 'animation (using first frame only)' in image 'a.gif'. Image may "
                       "not display correctly.\n");
  }
}
}  // namespace

void vTaskDelay(uint32_t) {}
void logPrintf(const char*, const char*, const char* format, ...) {
  char out[256];
  va_list args;
  va_start(args, format);
  require(loglite::format(out, sizeof(out), format, args), std::string("newlib format: ") + format);
  va_end(args);
  lines += out;
  ++count;
}

int main() {
  scales();
  texts();
  everyEvent();
  closedInput();
  std::puts("image diagnostics passed");
}
