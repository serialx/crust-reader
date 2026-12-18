#include "DictHtmlPages.h"

#include <Arduino.h>
#ifdef XP_APP_TEST
#include <Epub/parsers/ChapterHtmlSlimParser.h>
#endif
#include <HalStorage.h>
#include <Logging.h>
#include <Memory.h>
#include <xp_ffi.h>

#include <algorithm>
#include <cctype>
#include <cstring>

#ifdef XP_APP_TEST
#include "CrossPointSettings.h"

namespace {
constexpr const char* TMP_HTML_PATH = "/.crosspoint/dicthtml.tmp";
constexpr size_t MAX_STYLED_PAGES = 64;

bool writeNormalizedXhtml(std::string_view html, HalFile& file) {
  return xp_dictionary_html(
      reinterpret_cast<const uint8_t*>(html.data()), html.size(), &file,
      [](void* ctx, const uint8_t* data, size_t size) { return static_cast<HalFile*>(ctx)->write(data, size); });
}

}  // namespace

bool buildDictionaryHtmlPages(GfxRenderer& renderer, std::string_view definition, const uint16_t viewportWidth,
                              const uint16_t viewportHeight, std::vector<std::unique_ptr<Page>>& pagesOut) {
  if (!xp_dictionary_html_ready(ESP.getFreeHeap(), ESP.getMaxAllocHeap())) {
    LOG_ERR("DHTML", "Low heap for styled definition (%u free, %u max block)", ESP.getFreeHeap(),
            ESP.getMaxAllocHeap());
    return false;
  }

  {
    HalFile tmp = Storage.open(TMP_HTML_PATH, O_WRITE | O_CREAT | O_TRUNC);
    if (!tmp) {
      LOG_ERR("DHTML", "Cannot create %s", TMP_HTML_PATH);
      return false;
    }
    if (!writeNormalizedXhtml(definition, tmp)) {
      LOG_ERR("DHTML", "Short write to %s", TMP_HTML_PATH);
      return false;
    }
  }  // destructor closes the file before the parser reopens the same path

  pagesOut.clear();
  pagesOut.reserve(MAX_STYLED_PAGES);

  bool ok = false;
  const char* limitReason = nullptr;
  size_t retainedElements = 0;
  {
    const std::string tmpPath = TMP_HTML_PATH;  // the parser stores a reference
    std::unique_ptr<ChapterHtmlSlimParser> parser;
    parser = makeUniqueNoThrow<ChapterHtmlSlimParser>(
        nullptr, tmpPath, renderer, SETTINGS.getReaderFontId(), SETTINGS.getReaderLineCompression(),
        SETTINGS.extraParagraphSpacing, SETTINGS.paragraphAlignment, viewportWidth, viewportHeight,
        SETTINGS.hyphenationEnabled, SETTINGS.focusReadingEnabled,
        [&pagesOut, &parser, &retainedElements, &limitReason](std::unique_ptr<Page> page, uint16_t, uint16_t,
                                                              uint32_t) {
          if (limitReason) return;
          const size_t pageElements = page->elementCount();
          static constexpr const char* reasons[] = {nullptr, "page count", "element count", "free heap"};
          static_assert(XP_DICTIONARY_HTML_LIMIT_OK == 0 && XP_DICTIONARY_HTML_LIMIT_PAGES == 1 &&
                        XP_DICTIONARY_HTML_LIMIT_ELEMENTS == 2 && XP_DICTIONARY_HTML_LIMIT_HEAP == 3);
          static_assert(sizeof(reasons) / sizeof(reasons[0]) == XP_DICTIONARY_HTML_LIMIT_HEAP + 1);
          limitReason = reasons[xp_dictionary_html_limit(pagesOut.size(), retainedElements, pageElements,
                                                         ESP.getFreeHeap(), ESP.getMaxAllocHeap())];
          if (limitReason != nullptr) {
            LOG_ERR("DHTML", "Styled definition stopped on %s (pages=%u elements=%u free=%u contig=%u)", limitReason,
                    static_cast<unsigned>(pagesOut.size()), static_cast<unsigned>(retainedElements + pageElements),
                    ESP.getFreeHeap(), ESP.getMaxAllocHeap());
            pagesOut.clear();
            parser->requestStop();
            return;
          }
          retainedElements += pageElements;
          pagesOut.push_back(std::move(page));
        },
        /*embeddedStyle=*/false, /*contentBase=*/"", /*imageBasePath=*/"", /*imageRendering=*/2);
    if (!parser) {
      LOG_ERR("DHTML", "OOM: ChapterHtmlSlimParser");
    } else {
      parser->setTextSpacing(SETTINGS.getCharacterSpacing(), SETTINGS.wordSpacing);
      parser->setParagraphIndentSpaces(SETTINGS.paragraphIndentSpaces);
      ok = parser->parseAndBuildPages();  // closes the file on both outcomes
    }
  }
  Storage.remove(TMP_HTML_PATH);

  if (limitReason) {
    LOG_ERR("DHTML", "Styled definition exceeded page heap budget");
  }
  if (!ok || limitReason || pagesOut.empty()) {
    if (!ok && !limitReason) {
      LOG_ERR("DHTML", "Definition parse/layout failed");
    } else if (!limitReason && pagesOut.empty()) {
      LOG_ERR("DHTML", "Definition produced no styled pages");
    }
    pagesOut.clear();
    return false;
  }
  return true;
}

#endif

bool HtmlPages::reserve(size_t limit) {
  clear();
  if (capacity >= limit) return true;
  auto slots = makeUniqueNoThrow<std::unique_ptr<Page>[]>(limit);
  if (!slots) {
    LOG_ERR("DHTML", "OOM: page handles (%u bytes)", static_cast<unsigned>(limit * sizeof(std::unique_ptr<Page>)));
    return false;
  }
  entries = std::move(slots);
  capacity = limit;
  return true;
}

// Rust fills and validates the trailing arena before publishing any pages.
// As with borrowed reader pages, selection resolves element views on demand.
uint8_t* HtmlPages::append(const XpPageInfo& info, uint32_t visible) {
  if (count >= capacity || info.arena_size > SIZE_MAX - sizeof(Page)) return nullptr;
  // The Page handle takes this block and releases it with Page::operator delete.
  const auto bytes = sizeof(Page) + info.arena_size;
  void* block = ::operator new(bytes, std::nothrow);
  if (!block) {
    LOG_ERR("PGE", "OOM: decoded Page (%u bytes)", static_cast<unsigned>(bytes));
    return nullptr;
  }
  auto& page = entries[count++];
  page.reset(::new (block) Page);
  page->ownership = Page::Ownership::Borrowed;
  page->info = info;
  page->visibleTextOffset = visible;
  page->arenaSize = info.arena_size;
  page->arena = static_cast<uint8_t*>(block) + sizeof(Page);
  return page->arena;
}

#ifndef XP_APP_TEST
#include <Epub/hyphenation/Hyphenator.h>

static_assert(sizeof(HalFile) <= 4 * sizeof(uintptr_t) && alignof(HalFile) <= alignof(uintptr_t));
const XpHtmlStorage XP_HTML_STORAGE = {
    .open =
        [](void* storage, const uint8_t* path) {
          auto* file =
              ::new (storage) HalFile(Storage.open(reinterpret_cast<const char*>(path), O_WRITE | O_CREAT | O_TRUNC));
          return static_cast<bool>(*file);
        },
    .write = [](void* storage, const uint8_t* bytes,
                size_t len) { return static_cast<HalFile*>(storage)->write(bytes, len); },
    .close = [](void* storage) { std::destroy_at(static_cast<HalFile*>(storage)); },
    .language = Hyphenator::preferredLanguageId,
    .reserve = [](void* pages, size_t limit) { return static_cast<HtmlPages*>(pages)->reserve(limit); },
    .append = [](void* pages, const XpPageInfo* info,
                 uint32_t visible) { return static_cast<HtmlPages*>(pages)->append(*info, visible); },
    .clear = [](void* pages) { static_cast<HtmlPages*>(pages)->clear(); },
};

bool buildDictionaryHtmlPages(GfxRenderer&, std::string_view definition, uint16_t width, uint16_t height,
                              HtmlPages& pagesOut) {
  return xp_dictionary_html_pages(reinterpret_cast<const uint8_t*>(definition.data()), definition.size(), width, height,
                                  &pagesOut) != 0;
}
#endif
