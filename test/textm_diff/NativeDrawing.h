#pragma once

#include <array>
#include <vector>

// J5D observations, independent of pointer values and structure padding.
static void textPathTrace(GfxRenderer& renderer, EpdFont& font) {
  static uint64_t hash;
  static XpNativeProvider original;
  static bool refuseBidi, refusePrepare;
  static auto record = [](uint32_t value) { hash = (hash ^ value) * 1099511628211ULL; };
  hash = 14695981039346656037ULL;
  original = renderer.textProvider();
  auto provider = original;
  provider.bidiAcquire = []() -> void* {
    record(0x1000001);
    return refuseBidi ? nullptr : original.bidiAcquire();
  };
  provider.bidiRelease = [] {
    record(0x1000002);
    original.bidiRelease();
  };
  const auto prepare = [](void* ctx, const uint8_t* bytes, size_t len) -> const void* const* {
    record(0x1000003);
    for (size_t i = 0; i < len; ++i) record(bytes[i]);
    return refusePrepare ? nullptr : reinterpret_cast<const void* const*>(&static_cast<EpdFont*>(ctx)->data);
  };
  const auto emit = [](void*, const XpGlyphPlacement* p) {
    record(0x1000004);
    record(p->codepoint);
    record(p->x);
    record(p->y);
    record(p->scaleNum);
    record(p->scaleDen);
    record(p->glyph != nullptr);
  };
  for (const char* text : {"", "AV office", "W\u0301\u0327 AV", "abc مرحبا", "नमस्ते", "ABC אבג 12"}) {
    auto data = reinterpret_cast<const uint8_t*>(text);
    const size_t len = strlen(text);
    for (int direction : {-1, 0, 1}) {
      for (int fault = 0; fault < 4; ++fault) {
        refuseBidi = fault & 1;
        refusePrepare = fault & 2;
        for (uint8_t style : {0, 1, 16, 128}) {
          record(xp_native_width(&provider, 1, data, len, style, direction));
          for (uint8_t mode : {0, 1}) {
            record(xp_native_advance(&provider, 1, data, len, style, -2, direction, mode));
            xp_native_draw(&provider, 1, data, len, style, -2, direction, mode, &font, prepare, emit);
          }
        }
      }
    }
  }
  std::printf("text path trace %llx\n", static_cast<unsigned long long>(hash));
  require(hash == 0x34941cca9c973347ULL, "text path trace changed");
}

// Emission may evict the consumed bitmap tables. The next query must reread
// the selected EpdFont slot, while the previous advance remains a copied value.
void nativeDrawing(GfxRenderer& renderer) {
  std::vector<EpdGlyph> oldGlyphs(3);
  std::array<EpdGlyph, 3> newGlyphs{};
  const EpdUnicodeInterval interval{65, 67, 0};
  for (size_t i = 0; i < 3; ++i) {
    oldGlyphs[i].advanceX = static_cast<uint16_t>((i + 1) * 16);
    newGlyphs[i].advanceX = static_cast<uint16_t>((i + 1) * 160);
  }
  EpdFontData oldData{}, newData{};
  oldData.glyph = oldGlyphs.data();
  newData.glyph = newGlyphs.data();
  oldData.intervals = newData.intervals = &interval;
  oldData.intervalCount = newData.intervalCount = 1;
  EpdFont font(&oldData);
  renderer.insertFont(3, EpdFontFamily(&font));
  struct State {
    EpdFont& font;
    EpdFontData& next;
    std::vector<EpdGlyph>& old;
    unsigned prepare = 0, emit = 0;
  } state{font, newData, oldGlyphs};
  auto provider = renderer.textProvider();
  provider.family = [](void*, int32_t, XpNativeFamily*) { require(false, "drawing built a family descriptor"); };
  xp_native_draw(
      &provider, 3, reinterpret_cast<const uint8_t*>("ABC"), 3, 0, 0, 0, false, &state,
      [](void* raw, const uint8_t*, size_t) -> const void* const* {
        auto& s = *static_cast<State*>(raw);
        ++s.prepare;
        return reinterpret_cast<const void* const*>(&s.font.data);
      },
      [](void* raw, const XpGlyphPlacement* placement) {
        auto& s = *static_cast<State*>(raw);
        constexpr int positions[]{0, 1, 21};
        require(s.emit < 3 && placement->x == positions[s.emit], "drawing retained stale metrics");
        require(placement->codepoint == 65 + s.emit && placement->glyph, "drawing lost its resident glyph");
        const auto* glyph = static_cast<const EpdGlyph*>(placement->glyph);
        require(glyph->advanceX == (s.emit ? (s.emit + 1) * 160 : 16), "drawing emitted a stale pointer");
        if (s.emit++ == 0) {
          s.font.data = &s.next;
          std::vector<EpdGlyph>().swap(s.old);
        }
      });
  require(state.prepare == 1 && state.emit == 3, "drawing callback count");
  renderer.removeFont(3);
  std::puts("native drawing: slot replacement/free passed; one prepare, three emissions, zero descriptors");
}
