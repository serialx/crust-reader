// Compare the Rust BMP reader with the pinned C++ one. See ../README.md.
#include <algorithm>
#include <array>
#include <chrono>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <functional>
#include <new>
#include <random>

#include "../reference/BitmapHelpers.h"
#include "trace.h"

Trace trace;

// The pinned C++ takes its blocks here and Rust through heap_caps_malloc().
void* operator new(size_t bytes, const std::nothrow_t&) noexcept {
  return trace.block(0) ? std::malloc(bytes) : nullptr;
}
void* operator new[](size_t bytes, const std::nothrow_t&) noexcept {
  return trace.block(bytes) ? std::malloc(bytes) : nullptr;
}
void* operator new(size_t bytes) {
  if (auto* data = std::malloc(bytes)) return data;
  std::abort();
}
void* operator new[](size_t bytes) { return ::operator new(bytes); }
void operator delete(void* data) noexcept { std::free(data); }
void operator delete[](void* data) noexcept { std::free(data); }
void operator delete(void* data, size_t) noexcept { std::free(data); }
void operator delete[](void* data, size_t) noexcept { std::free(data); }
extern "C" bool xp_test_heap_block(size_t bytes) { return trace.block(bytes); }

namespace {
long compared = 0;
int lastCalls = 0, lastBlocks = 0;
constexpr std::array<uint8_t, 4> EVEN{0, 85, 170, 255}, UNEVEN{0, 72, 158, 254};

Trace observe(const Side& side, const Case& c, int refusedCall, int refusedBlock) {
  trace = {};
  trace.bytes = &c.bytes;
  trace.size = c.size;
  trace.refusedCall = refusedCall;
  trace.refusedBlock = refusedBlock;
  trace.entries.reserve(256);
  side.run(c);
  return std::move(trace);
}

[[noreturn]] void differ(const Case& c, const Trace& a, const Trace& b, const char* what) {
  size_t at = 0;
  while (at < a.entries.size() && at < b.entries.size() && a.entries[at] == b.entries[at]) ++at;
  printf("DIFFERENT %s: entry %zu of %zu/%zu, dithering %d, original %d, refused call %d, block %d\n", what, at,
         a.entries.size(), b.entries.size(), c.dithering, c.original, a.refusedCall, a.refusedBlock);
  for (const auto* t : {&a, &b}) {
    for (size_t i = at > 8 ? at - 8 : 0; i < t->entries.size() && i < at + 6; ++i)
      printf(" %lld", static_cast<long long>(t->entries[i]));
    printf("\n%s", t->lines.c_str());
  }
  for (size_t i = 0; i < c.bytes.size() && i < 70; ++i) printf("%02x", c.bytes[i]);
  printf(" (%zu bytes)\n", c.bytes.size());
  exit(1);
}

Trace compare(const Case& c, const char* what, int refusedCall = -1, int refusedBlock = -1) {
  const Trace a = observe(PARENT, c, refusedCall, refusedBlock);
  const Trace b = observe(RUST, c, refusedCall, refusedBlock);
  ++compared;
  if (a.entries != b.entries || a.lines != b.lines) differ(c, a, b, what);
  return a;
}

using Random = std::mt19937;
int pick(Random& random, int count) { return static_cast<int>(random() % static_cast<unsigned>(count)); }

struct Shape {
  int bits = 8, width = 1, height = 1, colors = 0;
  bool topDown = false;
  int palette = 0;  // 0 random, 1 the panel levels, 2 the levels a little off, 3 reversed gray, 4 black and white
  int infoBytes = 40, gap = 0, compression = 0;
};

void put32(std::vector<uint8_t>& out, uint32_t value) {
  for (int i = 0; i < 4; ++i) out.push_back(value >> (8 * i));
}

std::vector<uint8_t> picture(const Shape& s, Random& random) {
  const int stride = (s.width * s.bits + 31) / 32 * 4;
  const int colors = s.bits > 8 ? s.colors : s.colors ? s.colors : 1 << s.bits;
  const uint32_t offset = 14 + s.infoBytes + colors * 4 + s.gap;
  std::vector<uint8_t> out{'B', 'M'};
  put32(out, offset + stride * s.height);
  put32(out, 0);
  put32(out, offset);
  put32(out, s.infoBytes);
  put32(out, s.width);
  put32(out, s.topDown ? -s.height : s.height);
  out.insert(out.end(), {1, 0, static_cast<uint8_t>(s.bits), 0});
  put32(out, s.compression);
  put32(out, stride * s.height);
  put32(out, 2835);
  put32(out, 2835);
  put32(out, s.colors);
  put32(out, 0);
  out.resize(14 + s.infoBytes, 0x5a);
  for (int i = 0; i < colors; ++i) {
    int gray = i * 255 / std::max(1, colors - 1);
    if (s.palette == 1) gray = (i % 4) * 85;
    if (s.palette == 2) gray = std::clamp((i % 4) * 85 + pick(random, 45) - 22, 0, 255);
    if (s.palette == 3) gray = 255 - gray;
    if (s.palette == 4) gray = i & 1 ? 255 : 0;
    const uint32_t color = s.palette == 0 ? random() : gray * 0x010101u;
    put32(out, color);
  }
  out.resize(offset, 0xa5);
  for (int i = 0; i < stride * s.height; ++i) out.push_back(random());
  // Smooth areas keep the dithering error small; random bytes alone always clamp it.
  if (random() & 1)
    for (size_t i = offset; i < out.size(); ++i) out[i] = (i - offset) / 7 + (random() & 15);
  return out;
}

std::vector<Step> script(const Shape& s, Random& random) {
  std::vector<Step> steps{{Step::Parse}, {Step::Complete}};
  for (int i = 0; i < s.height + 1; ++i) steps.push_back({Step::Next});
  steps.push_back({Step::Rewind});
  for (int i = 0; i < std::min(3, s.height); ++i) steps.push_back({Step::Next});
  for (int i = 0; i < 6; ++i) {
    steps.push_back({Step::SeekRow, pick(random, s.height + 2) - 1});
    steps.push_back({Step::Next});
    steps.push_back({Step::Gray, pick(random, s.height + 2) - 1});
    steps.push_back({Step::Next});
  }
  for (const int on : {1, 1, 0}) {
    steps.push_back({Step::Dither, on});
    steps.push_back({Step::Rewind});
    for (int i = 0; i < std::min(4, s.height); ++i) steps.push_back({Step::Next});
  }
  steps.push_back({Step::Parse});
  steps.push_back({Step::Next});
  return steps;
}

template <typename Use>
void settings(Case& c, const Shape& s, Use&& use) {
  for (int mode = 0; mode < (s.bits > 2 ? 4 : 2); ++mode) {
    c.dithering = mode != 0;
    c.original = mode >= 2;
    setPanelGrayLevels((mode == 3 ? UNEVEN : EVEN).data());
    use();
  }
}

void rows(int bits) {
  Random random(bits);
  std::vector<int> widths;
  for (int w = 1; w <= 67; ++w) widths.push_back(w);
  for (const int w : {95, 96, 97, 127, 128, 129, 255, 256, 257, 511, 512, 513, 799, 800, 1023, 2047, 2048})
    widths.push_back(w);
  for (const int width : widths) {
    for (int round = 0; round < 20; ++round) {
      Shape s{.bits = bits, .width = width, .topDown = (round & 1) != 0, .palette = round % 5};
      s.height = round < 14 ? 1 + pick(random, 9) : 1 + pick(random, width > 300 ? 40 : 150);
      if (bits <= 8 && round % 4 == 3) s.colors = 1 + pick(random, 1 << bits);
      if (bits > 8 && round % 7 == 3) s.colors = 1 + pick(random, 256);
      if (bits == 32 && round % 3 == 0) s.compression = 3;
      if (round % 6 == 5) s.infoBytes = 124, s.gap = pick(random, 9);
      Case c{.bytes = picture(s, random)};
      c.steps = script(s, random);
      settings(c, s, [&] { compare(c, "rows"); });
    }
  }
}

// A used reader keeps its window for the next picture of any size.
void sizes() {
  Random random(3);
  for (const int width : {1, 9, 100, 1000, 2048})
    for (const int height : {1, 200, 3072})
      for (const int bits : {1, 2, 4, 8, 24, 32}) {
        if (width * height * bits > 40000000) continue;
        Shape s{.bits = bits, .width = width, .height = height, .topDown = (height & 1) != 0};
        Case c{.bytes = picture(s, random), .dithering = true};
        c.steps.push_back({Step::Parse});
        for (int i = 0; i < height; ++i) c.steps.push_back({Step::Next});
        compare(c, "sizes");
      }
}

// exFAT files can place the rows above four gigabytes.
void large() {
  Random random(4);
  for (const uint32_t offset : {0xffffffffu, 0xfffffff0u, 0xffffff00u, 0x80000000u, 0x7ffffffeu})
    for (const int bits : {1, 8, 32})
      for (const bool topDown : {false, true})
        for (const uint64_t size : {0x200000000ull, 0xffffffffull, offset + 40ull}) {
          Shape s{.bits = bits, .width = 21, .height = 9, .topDown = topDown};
          Case c{.bytes = picture(s, random), .size = size};
          for (int i = 0; i < 4; ++i) c.bytes[10 + i] = offset >> (8 * i);
          c.steps = script(s, random);
          for (int row = 0; row < 9; ++row) c.steps.push_back({Step::SeekRow, row});
          compare(c, "large");
        }
}

std::vector<Case> small(Random& random) {
  std::vector<Case> cases;
  for (const int bits : {1, 2, 4, 8, 24, 32})
    for (int i = 0; i < 6; ++i) {
      Shape s{.bits = bits,
              .width = 1 + pick(random, 40),
              .height = 1 + pick(random, 6),
              .topDown = (i & 1) != 0,
              .palette = i % 5};
      if (bits == 8) s.colors = 1 + pick(random, 9);
      if (bits > 8 && i % 3 == 0) s.colors = 3;
      Case c{.bytes = picture(s, random), .dithering = i >= 2, .original = i >= 4};
      c.steps = script(s, random);
      cases.push_back(std::move(c));
    }
  return cases;
}

void damaged(int seed) {
  Random random(seed + 100);
  setPanelGrayLevels(EVEN.data());
  constexpr uint32_t VALUES[] = {0,          1,          2,          3,          39,         40,         41,
                                 255,        256,        257,        2047,       2048,       2049,       3071,
                                 3072,       3073,       0x7fffffff, 0x80000000, 0x80000001, 0xffffffff, 0xfffffff0,
                                 0xfffff400, 0xfffff3ff, 0xfffff800, 0x7ffffff0, 0x10000,    0x1ffff,    24,
                                 32,         16,         8,          4,          0xffffffd8, 70,         54};
  constexpr int FIELDS[][2] = {{0, 2},  {2, 4},  {6, 2},  {8, 2},  {10, 4}, {14, 4}, {18, 4}, {22, 4},
                               {26, 2}, {28, 2}, {30, 4}, {34, 4}, {38, 4}, {42, 4}, {46, 4}, {50, 4}};
  const auto write = [](std::vector<uint8_t>& bytes, const int (&field)[2], uint32_t value) {
    for (int i = 0; i < field[1]; ++i) bytes[field[0] + i] = value >> (8 * i);
  };
  const auto cases = small(random);
  for (const auto& original : cases) {
    for (const auto& field : FIELDS)
      for (const auto value : VALUES) {
        Case c = original;
        write(c.bytes, field, value);
        compare(c, "header field");
      }
    for (size_t size = 0; size < original.bytes.size(); ++size) {
      Case c = original;
      c.bytes.resize(size);
      compare(c, "short file");
    }
    const int calls = compare(original, "file call").calls;
    for (int i = 0; i < calls; ++i) compare(original, "refused file call", i);
  }
  for (int i = 0; i < 60000; ++i) {
    Case c = cases[pick(random, cases.size())];
    const int changes = 1 + pick(random, 4);
    for (int k = 0; k < changes; ++k) {
      switch (pick(random, 4)) {
        case 0:
          write(c.bytes, FIELDS[pick(random, 16)], VALUES[pick(random, std::size(VALUES))]);
          break;
        case 1:
          write(c.bytes, FIELDS[pick(random, 16)], pick(random, 300));
          break;
        case 2:
          c.bytes[pick(random, std::min<int>(c.bytes.size(), 100))] = random();
          break;
        default:
          c.bytes[pick(random, c.bytes.size())] ^= 1u << pick(random, 8);
          break;
      }
    }
    if (pick(random, 8) == 0) c.bytes.resize(pick(random, c.bytes.size() + 1));
    compare(c, "random damage", pick(random, 6) ? -1 : pick(random, 60));
  }
}

void memory() {
  Random random(9);
  for (int round = 0; round < 40; ++round)
    for (auto& c : small(random)) {
      const int blocks = compare(c, "blocks").blocks;
      for (int i = 0; i < blocks; ++i) compare(c, "refused block", -1, i);
    }
  Case closed = small(random)[0];
  closed.steps = {{Step::Parse}};
  for (const auto* side : {&PARENT, &RUST}) {
    trace = {};
    trace.bytes = &closed.bytes;
    trace.open = false;
    side->run(closed);
    if (trace.entries != std::vector<int64_t>{'#', 1}) exit(1);
  }
}

struct Panel {
  int width, height;
};
constexpr Panel PANELS[] = {{800, 480}, {792, 528}, {64, 40}, {96, 200}};

std::vector<uint8_t> scaled(const Case& c, const char* what, Panel panel, bool crop, int refusedCall = -1,
                            int refusedBlock = -1, int64_t limit = INT64_MAX) {
  Trace traces[2];
  std::vector<uint8_t> outputs[2];
  for (int i = 0; i < 2; ++i) {
    trace = {};
    trace.bytes = &c.bytes;
    trace.panelWidth = panel.width;
    trace.panelHeight = panel.height;
    trace.refusedCall = refusedCall;
    trace.refusedBlock = refusedBlock;
    trace.outputLimit = limit;
    trace.entries.reserve(4096);
    (i ? RUST : PARENT).convert(c, crop, false, outputs[i]);
    traces[i] = std::move(trace);
  }
  ++compared;
  if (traces[0].entries != traces[1].entries || traces[0].lines != traces[1].lines)
    differ(c, traces[0], traces[1], what);
  if (outputs[0] != outputs[1]) {
    size_t at = 0;
    while (at < outputs[0].size() && at < outputs[1].size() && outputs[0][at] == outputs[1][at]) ++at;
    printf("OUTPUT: byte %zu of %zu/%zu, panel %dx%d, crop %d\n", at, outputs[0].size(), outputs[1].size(), panel.width,
           panel.height, crop);
    differ(c, traces[0], traces[1], what);
  }
  lastCalls = traces[0].calls;
  lastBlocks = traces[0].blocks;
  return outputs[0];
}

void converted(int bits) {
  Random random(bits + 50);
  // The exact panel, one line off, larger, smaller, wide and tall pictures; then every width of a word.
  std::vector<std::array<int, 2>> sizes{{480, 800}, {528, 792},   {479, 800}, {480, 799}, {529, 792}, {40, 64},
                                        {600, 900}, {1200, 1600}, {300, 500}, {5, 900},   {900, 5},   {1, 1},
                                        {1, 300},   {300, 1},     {2048, 40}, {30, 3000}};
  for (int width = 33; width <= 65; ++width) sizes.push_back({width, 1 + pick(random, 90)});
  int round = 0;
  for (const auto& size : sizes)
    for (const auto& panel : PANELS)
      for (const bool crop : {false, true}) {
        ++round;
        Shape s{.bits = bits, .width = size[0], .height = size[1], .topDown = (round % 3) == 0, .palette = round % 5};
        if (bits <= 8 && round % 7 == 3) s.colors = 1 + pick(random, 1 << bits);
        Case c{.bytes = picture(s, random)};
        settings(c, s, [&] {
          if (!c.dithering || c.original) scaled(c, "converted", panel, crop);
        });
      }
}

void convertedDamage(int seed) {
  Random random(seed + 70);
  setPanelGrayLevels(UNEVEN.data());
  for (auto& c : small(random))
    for (const bool crop : {false, true}) {
      const Panel panel = PANELS[2 + pick(random, 2)];
      const auto bytes = scaled(c, "whole", panel, crop);
      const int calls = lastCalls, blocks = lastBlocks;
      for (int i = 0; i < calls; ++i) scaled(c, "refused file call", panel, crop, i);
      for (int i = 0; i < blocks; ++i) scaled(c, "refused block", panel, crop, -1, i);
      for (const size_t limit :
           {size_t{0}, size_t{1}, size_t{61}, size_t{69}, size_t{70}, size_t{71}, size_t{200}, bytes.size() - 1})
        scaled(c, "full card", panel, crop, -1, -1, limit);
      for (size_t size = 0; size < c.bytes.size(); size += 1 + size / 60) {
        Case part = c;
        part.bytes.resize(size);
        scaled(part, "short file", panel, crop);
      }
      for (int i = 0; i < 150; ++i) {
        Case bad = c;
        bad.bytes[pick(random, i % 2 ? 54 : static_cast<int>(bad.bytes.size()))] = random();
        scaled(bad, "random damage", panel, crop);
      }
    }
}

int speed() {
  Random random(5);
  bool slow = false;
  for (const int bits : {1, 2, 4, 8, 24, 32})
    for (const bool dithering : {false, true}) {
      if (dithering && bits <= 2) continue;
      const auto bytes = picture({.bits = bits, .width = 800, .height = 480}, random);
      const double parent = PARENT.speed(bytes, dithering, 60), rust = RUST.speed(bytes, dithering, 60);
      printf("%2d bits%s: C++ %.0f rows/s, Rust %.0f rows/s (%.2f)\n", bits, dithering ? ", dithered" : "", parent,
             rust, rust / parent);
      slow |= rust < 0.9 * parent;
    }
  for (const int bits : {1, 8, 24, 32})
    for (const int width : {300, 960}) {
      const Case c{.bytes = picture({.bits = bits, .width = width, .height = width * 5 / 3}, random)};
      double best[2] = {1e9, 1e9};
      std::vector<uint8_t> bytes;
      for (int i = 0; i < 40; ++i) {
        trace = {};
        trace.bytes = &c.bytes;
        trace.panelWidth = 800;
        trace.panelHeight = 480;
        const auto start = std::chrono::steady_clock::now();
        if (!(i % 2 ? RUST : PARENT).convert(c, false, false, bytes)) return 1;
        best[i % 2] =
            std::min(best[i % 2], std::chrono::duration<double>(std::chrono::steady_clock::now() - start).count());
      }
      printf("convert %2d bits, %d wide: C++ %.0f rows/s, Rust %.0f rows/s (%.2f)\n", bits, width, 800 / best[0],
             800 / best[1], best[0] / best[1]);
      slow |= best[1] > best[0] / 0.9;
    }
  return slow;
}
}  // namespace

int main(int argc, char** argv) {
  const std::string part = argc > 1 ? argv[1] : "";
  const int value = argc > 2 ? atoi(argv[2]) : 0;
  if (part == "rows")
    rows(value);
  else if (part == "sizes")
    sizes();
  else if (part == "large")
    large();
  else if (part == "damaged")
    damaged(value);
  else if (part == "memory")
    memory();
  else if (part == "converted")
    converted(value);
  else if (part == "converted-damage")
    convertedDamage(value);
  else if (part == "speed")
    return speed();
  else
    return 2;
  printf("%s %d: %ld equal runs\n", part.c_str(), value, compared);
  return compared ? 0 : 1;
}
