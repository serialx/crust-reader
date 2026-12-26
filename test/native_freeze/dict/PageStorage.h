#pragma once

// Keep the real leaves for all three operations. No file or language service
// runs in this probe. The callback table lives for the entire Rust call.
static bool unexpectedOpen(void*, const uint8_t*) { std::abort(); }
static size_t unexpectedWrite(void*, const uint8_t*, size_t) { std::abort(); }
static void unexpectedClose(void*) { std::abort(); }
static int32_t unexpectedLanguage() { std::abort(); }
const XpHtmlStorage XP_HTML_STORAGE = {
    .open = unexpectedOpen,
    .write = unexpectedWrite,
    .close = unexpectedClose,
    .language = unexpectedLanguage,
#include "page-storage.inc"
};

extern "C" size_t page_batch(void* pages, uint32_t first, size_t requested);
static size_t validated;

static void* pageBlock(size_t bytes) {
  if (batchActive && fail("page block", bytes)) return nullptr;
  return ::operator new(bytes, std::nothrow);
}

static void expose(const HtmlPages& pages) {
  // Read only the slot identity. The observer never opens an unchecked arena.
  assert(!pages.empty() && pages[pages.size() - 1]);
  printf("expose %zu validated %zu last %u\n", pages.size(), validated, pages[pages.size() - 1]->visibleTextOffset);
}

extern "C" bool page_appended(void* out, uint32_t visible) {
  const auto& pages = *static_cast<HtmlPages*>(out);
  assert(pages.size() == validated + 1 && pages[validated]);
  const auto& page = *pages[validated];
  assert(page.visibleTextOffset == visible);
  assert(page.arena == reinterpret_cast<const uint8_t*>(&page) + sizeof(Page));
  assert(page.arenaSize == page.info.arena_size);
  if (fault == "early-page") expose(pages);
  printf("append %zu %u %zu\n", validated, visible, page.arenaSize);
  return !fail("accept page");
}

extern "C" void page_validated(uint32_t visible) {
  printf("validated %zu %u\n", validated, visible);
  ++validated;
}

extern "C" void pages_ready(void* out) {
  const auto& pages = *static_cast<HtmlPages*>(out);
  assert(validated == pages.size());
  expose(pages);
}

static size_t batch(HtmlPages& pages, uint32_t first, size_t count) {
  validated = 0;
  batchActive = true;
  printf("begin %u %zu\n", first, count);
  if (fault == "reserve-twice") XP_HTML_STORAGE.reserve(&pages, 64);
  auto result = page_batch(&pages, first, count);
  batchActive = false;
  printf("finish %zu %zu\n", result, pages.size());
  assert(pages.size() == result);
  return result;
}
