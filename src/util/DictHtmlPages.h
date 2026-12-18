#pragma once

#include <Epub/Page.h>

#include <memory>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

class GfxRenderer;

// Fixed once per layout. The selection child borrows the same contiguous Page handles.
class HtmlPages {
  std::unique_ptr<std::unique_ptr<Page>[]> entries;
  size_t count = 0;
  size_t capacity = 0;

 public:
  HtmlPages() = default;
  HtmlPages(HtmlPages&& other) noexcept { *this = std::move(other); }
  HtmlPages& operator=(HtmlPages&& other) noexcept {
    entries = std::move(other.entries);
    count = std::exchange(other.count, 0);
    capacity = std::exchange(other.capacity, 0);
    return *this;
  }
  bool reserve(size_t limit);
  uint8_t* append(const XpPageInfo& info, uint32_t visible);
  void resize(size_t keep) {
    while (count > keep) entries[--count].reset();
  }
  void clear() { resize(0); }
  bool empty() const { return count == 0; }
  size_t size() const { return count; }
  const auto& operator[](size_t i) const { return entries[i]; }
  const auto* begin() const { return entries.get(); }
  const auto* end() const { return begin() + count; }
};

#ifdef XP_APP_TEST
bool buildDictionaryHtmlPages(GfxRenderer& renderer, std::string_view definition, uint16_t viewportWidth,
                              uint16_t viewportHeight, std::vector<std::unique_ptr<Page>>& pagesOut);
#endif

// Lays out a StarDict HTML definition through the EPUB chapter parser,
// yielding the same styled, paginated Pages the reader renders. Returns false
// when the fragment cannot be normalized into parseable XHTML (or on OOM) —
// the caller falls back to the plain-text viewer path.
bool buildDictionaryHtmlPages(GfxRenderer& renderer, std::string_view definition, uint16_t viewportWidth,
                              uint16_t viewportHeight, HtmlPages& pagesOut);
