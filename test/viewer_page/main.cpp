// Compare the Rust viewer page with the pinned C++ one: heap blocks, file calls, results and pixels.
#include <algorithm>
#include <array>
#include <cstdio>
#include <cstdlib>
#include <new>
#include <random>
#include <string_view>

#include "case.h"

Trace trace;

void* operator new(size_t bytes, const std::nothrow_t&) noexcept {
  return trace.block(0) ? std::malloc(bytes) : nullptr;
}
void* operator new[](size_t bytes, const std::nothrow_t&) noexcept {
  return trace.block(bytes) ? std::malloc(bytes) : nullptr;
}
extern "C" bool xp_test_heap_block(size_t bytes) { return trace.block(bytes); }

namespace {
using Random = std::mt19937;
long compared = 0;
int pick(Random& random, int count) { return static_cast<int>(random() % static_cast<unsigned>(count)); }

Trace observe(PageRun run, const PageCase& c, int call, int block) {
  static const std::vector<uint8_t> none;
  trace = {};
  trace.bytes = c.bytes.empty() ? &none : &c.bytes;
  trace.refusedCall = call;
  trace.refusedBlock = block;
  trace.entries.reserve(4096);
  trace.watching = true;
  run(c);
  return std::move(trace);
}

Trace compare(const PageCase& c, const char* what, int call = -1, int block = -1) {
  const Trace a = observe(runParent, c, call, block);
  const Trace b = observe(runRust, c, call, block);
  ++compared;
  if (a.entries == b.entries && a.lines == b.lines) return a;
  size_t at = 0;
  while (at < a.entries.size() && at < b.entries.size() && a.entries[at] == b.entries[at]) ++at;
  printf(
      "DIFFERENT %s: entry %zu of %zu/%zu, panel %d, orientation %d, place %d,%d %dx%d, inverted %d, call %d, block "
      "%d\n",
      what, at, a.entries.size(), b.entries.size(), c.target.width, c.target.orientation, c.x, c.y, c.width, c.height,
      c.inverted, call, block);
  for (const auto* t : {&a, &b}) {
    for (size_t i = at > 8 ? at - 8 : 0; i < t->entries.size() && i < at + 6; ++i)
      printf(" %lld", static_cast<long long>(t->entries[i]));
    printf("\n%s", t->lines.c_str());
  }
  exit(1);
}

XpGlyphTarget panel(bool x4, uint8_t orientation) {
  XpGlyphTarget t{};
  t.width = x4 ? 800 : 792;
  t.height = x4 ? 480 : 528;
  t.stride = t.width / 8;
  t.rows = t.height;
  t.bufferLen = t.stride * t.height;
  t.clip = {0, 0, t.width, t.height};
  t.orientation = orientation;
  return t;
}
int screenWidth(const XpGlyphTarget& t) { return t.orientation & 1 ? t.width : t.height; }
int screenHeight(const XpGlyphTarget& t) { return t.orientation & 1 ? t.height : t.width; }

// boot::placement without a crop.
void place(PageCase& c, int w, int h) {
  const int sw = screenWidth(c.target), sh = screenHeight(c.target);
  c.width = w;
  c.height = h;
  c.x = (sw - w) / 2;
  c.y = (sh - h) / 2;
  if (w > sw || h > sh) {
    const float ratio = float(w) / h, screen = float(sw) / sh;
    c.x = ratio > screen ? 0 : std::lround((sw - sh * ratio) / 2.0f);
    c.y = ratio > screen ? std::lround((sh - sw / ratio) / 2.0f) : 0;
  }
}

void put(std::vector<uint8_t>& b, uint32_t v, int bytes) {
  while (bytes--) {
    b.push_back(v);
    v >>= 8;
  }
}
std::vector<uint8_t> bmp(Random& random, int w, int h, int bits, bool topDown, bool native) {
  const int colors = bits <= 8 ? 1 << bits : 0, stride = (w * bits + 31) / 32 * 4;
  std::vector<uint8_t> b{'B', 'M'};
  put(b, 54 + colors * 4 + stride * h, 4);
  put(b, 0, 4);
  put(b, 54 + colors * 4, 4);
  put(b, 40, 4);
  put(b, w, 4);
  put(b, topDown ? -h : h, 4);
  put(b, 1, 2);
  put(b, bits, 2);
  for (const uint32_t v : {0, stride * h, 2835, 2835, colors, 0}) put(b, v, 4);
  for (int i = 0; i < colors; ++i) put(b, native ? i * 255 / (colors - 1) * 0x10101 : random() & 0xffffff, 4);
  const size_t start = b.size();
  b.resize(start + size_t(stride) * h);
  // Slow changes, so all four levels occur, with noise.
  for (size_t i = start; i < b.size(); ++i) b[i] = (i - start) / 97 + (random() & 31);
  return b;
}

PageCase picture(Random& random, int w, int h, int bits) {
  PageCase c;
  c.target = panel(pick(random, 2), pick(random, 4));
  c.absolute = pick(random, 2);
  c.original = c.absolute && pick(random, 2);
  c.inverted = pick(random, 2);
  c.dithered = pick(random, 2);
  c.hints = pick(random, 2);
  c.again = !pick(random, 4);
  c.bytes = bmp(random, w, h, bits, pick(random, 2), pick(random, 2));
  place(c, w, h);
  return c;
}

const std::array<int, 6> BITS{1, 2, 4, 8, 24, 32};

// Every width modulo 32, below and above the screen, all depths and orientations.
void sizes(int part) {
  Random random(part);
  for (int i = part; i < 32 * 6; i += 4) {
    const int bits = BITS[i / 32];
    for (const int base : {1, 480, 768, 1184})
      compare(picture(random, base + i % 32, 40 + pick(random, 1000), bits), "size");
  }
  for (const auto& [w, h] :
       {std::pair{528, 792}, {480, 800}, {792, 528}, {800, 480}, {2048, 900}, {700, 3072}, {1, 3072}, {2048, 1}}) {
    const auto bits = BITS[(w + part) % 6];
    compare(picture(random, w, h, bits), "edge size");
  }
}

// Refuse each block and each file call once.
void refused(int part) {
  Random random(100 + part);
  for (int i = part; i < 24; i += 4) {
    const auto c = picture(random, i % 2 ? 900 : 100 + i, 300, BITS[i % 6]);
    const Trace all = compare(c, "refusal base");
    for (int block = 0; block < all.blocks; ++block) compare(c, "refused block", -1, block);
    for (int call = 0; call < all.calls; call += 1 + all.calls / 60) compare(c, "refused call", call);
  }
}

// Two dimensions and packed rows as a picture decoder sends them, also wrong ones.
void streams(int part) {
  Random random(200 + part);
  for (int i = 0; i < 400; ++i) {
    PageCase c;
    c.target = panel(pick(random, 2), pick(random, 4));
    c.gray = pick(random, 2);
    c.absolute = pick(random, 2);
    c.hints = pick(random, 2);
    const int sw = screenWidth(c.target), sh = screenHeight(c.target);
    c.width = i % 9 ? 1 + pick(random, sw) : sw;
    c.height = i % 9 ? 1 + pick(random, sh) : sh;
    c.x = pick(random, sw - c.width + 1);
    c.y = pick(random, sh - c.height + 1);
    const int fault = pick(random, 12);
    if (fault == 1) c.x = sw - c.width + 1;
    if (fault == 2) c.y = -1;
    if (fault == 3) c.width = pick(random, 2) ? 0 : sw + 1;
    if (fault == 4) c.target.plane = 1;
    if (fault == 5) c.target.absolute = 1;
    if (fault == 6) c.target.originY = 80;
    std::vector<uint8_t> pixels((c.width + 3) / 4 * std::max(c.height, 0));
    for (auto& byte : pixels) byte = random();
    if (fault == 7) pixels.push_back(1);
    if (fault == 8 && !pixels.empty()) pixels.pop_back();
    for (int turn = 0; turn < 2; ++turn) {
      if (turn || fault != 9) c.writes.push_back({0, {}});
      for (const int side : {c.width, c.height}) {
        std::vector<uint8_t> size{uint8_t(side), uint8_t(side >> 8)};
        if (fault == 10 && !turn) size[pick(random, 2)] ^= 1;
        if (fault == 11 && !turn) size.resize(1);
        c.writes.push_back({1, size});
      }
      for (size_t at = 0; at < pixels.size();) {
        const size_t limit = turn ? 1 + pick(random, 3000) : (c.width + 3) / 4;
        const size_t count = std::min(pixels.size() - at, limit);
        c.writes.push_back({1, {pixels.begin() + at, pixels.begin() + at + count}});
        at += count;
      }
      c.writes.push_back({pick(random, 40) ? 2u : 3u, {}});
      if (pick(random, 2)) break;
    }
    if (!pick(random, 6)) c.writes.push_back({0, {}});
    const Trace all = compare(c, "stream");
    if (i % 20 == 0)
      for (int block = 0; block < all.blocks; ++block) compare(c, "stream block", -1, block);
  }
}
}  // namespace

int main(int argc, char** argv) {
  const std::string_view what = argc > 1 ? argv[1] : "";
  const int part = argc > 2 ? atoi(argv[2]) : 0;
  if (what == "sizes") sizes(part);
  if (what == "refused") refused(part);
  if (what == "streams") streams(part);
  if (!compared) return 2;
  printf("%ld equal pages\n", compared);
}
