#include <xp_book.h>
#include <xp_epub_session.h>
#include <xp_ffi.h>

#include <algorithm>
#include <cassert>
#include <cstring>
#include <memory>
#include <sstream>
#include <string>
#include <vector>

extern "C" size_t xp_test_dictionary_band(XpDefinitionSelectionView, int, int, uint8_t (*)[8192]);

namespace {
constexpr size_t MAX_LINE_BYTES = 191;
struct EpdFontFamily {
  enum { REGULAR = 0, BOLD = 1 };
};
struct GfxRenderer {
  int height;
  int getLineHeight(int, float) const { return height; }
};
struct Settings {
  float getReaderLineCompression() const { return 1; }
} SETTINGS;
size_t utf8SafeTruncateBuffer(const char* bytes, size_t len) {
  return xp_utf8_safe_truncate(reinterpret_cast<const uint8_t*>(bytes), len);
}
struct Page {
  std::vector<uint8_t> bytes;
  static size_t plainLineAllocationSize(size_t capacity, size_t lines) {
    return xp_book_page_allocation(40, xp_page_plain_line_arena_capacity(capacity, lines), 4, lines, 36);
  }
};
struct LinePageBuilder {
  XpPageBuilder state{};
  std::vector<uint8_t> bytes;
  static size_t capacityForLines(size_t n, size_t words, size_t total) {
    return xp_page_line_capacity(n, words, total, 0, 0, 0);
  }
  explicit LinePageBuilder(size_t cap) : bytes(cap) {}
  bool reset() { return !xp_page_builder_init(&state, bytes.data(), bytes.size()); }
  bool addLine(const XpParaLine& line, int x, int y) { return !xp_page_builder_line(&state, x, y, &line); }
  std::unique_ptr<Page> finish() {
    size_t n;
    if (xp_page_builder_finish(&state, &n)) return {};
    bytes.resize(n);
    return std::make_unique<Page>(std::move(bytes));
  }
};
struct DefinitionPayload {
  using Line = XpDefinitionLine;
  struct Slot {
    int linesPerPage;
    std::vector<Line> lines;
    std::string text;
    std::string_view textView() const { return text; }
  } slots[1];
  std::unique_ptr<Page> bandPlainPage(const GfxRenderer&, int, int) const;
};
#include "legacy/band.inc"
}  // namespace

int main(int argc, char** argv) {
  size_t detected = 0;
  const auto compare = [&](DefinitionPayload& payload) {
    auto& slot = payload.slots[0];
    const auto count = int(slot.lines.size());
    for (int rows : {1, 4, 16, 100}) {
      slot.linesPerPage = rows;
      XpDefinitionSelectionView view{{reinterpret_cast<const uint8_t*>(slot.text.data()), slot.text.size()},
                                     slot.lines.data(),
                                     slot.lines.size(),
                                     rows,
                                     nullptr};
      for (int page = 0; page * rows < std::max(count, 1); ++page) {
        auto expected = payload.bandPlainPage({19}, 1, page);
        uint8_t bytes[8192]{};
        const auto n = xp_test_dictionary_band(view, page, 19, &bytes);
        assert(bool(expected) == (n != 0));
        if (!expected) continue;
        assert(expected->bytes.size() == n && !memcmp(bytes, expected->bytes.data(), n));
        xp_test_dictionary_band(view, page, 20, &bytes);
        detected += memcmp(bytes, expected->bytes.data(), n) != 0;
      }
    }
  };
  for (int i = 1; i < argc; ++i) {
    DefinitionPayload payload;
    auto& slot = payload.slots[0];
    std::istringstream input(argv[i]);
    for (std::string row; std::getline(input, row);) {
      slot.lines.push_back({uint32_t(slot.text.size()), uint16_t(row.size()), false});
      slot.text += row + "\n";
    }
    compare(payload);
  }
  for (int count : {0, 1, 7, 33, 100}) {
    DefinitionPayload payload;
    auto& slot = payload.slots[0];
    for (int i = 0; i < count; ++i) {
      const std::string text = i % 3 == 0 ? "test" : i % 3 == 1 ? "" : std::string(190, 'x') + "字";
      slot.lines.push_back({uint32_t(slot.text.size()), uint16_t(text.size()), i % 2 != 0});
      slot.text += text;
    }
    compare(payload);
  }
  assert(detected);
}
