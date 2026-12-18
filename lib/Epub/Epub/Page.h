#pragma once
#include <HalStorage.h>

#include <algorithm>
#include <cstring>
#include <memory>
#include <span>
#include <string>
#include <utility>
#include <vector>

#include "FootnoteEntry.h"
#include "PageLink.h"
#include "blocks/ImageBlock.h"
#include "blocks/TextBlock.h"

enum PageElementTag : uint8_t {
  TAG_PageLine = 1,
  TAG_PageImage = 2,
  TAG_PageHorizontalRule = 3,
  TAG_PageDropCap = 4,
  TAG_PageBorderBox = 5,
};

#ifdef XP_PAGE_CODEC_TEST
// represents something that has been added to a page
class PageElement {
 public:
  int16_t xPos;
  int16_t yPos;
  explicit PageElement(const int16_t xPos, const int16_t yPos) : xPos(xPos), yPos(yPos) {}
  virtual ~PageElement() = default;
  virtual bool serialize(HalFile& file) = 0;
  virtual PageElementTag getTag() const = 0;  // Add type identification
};

// a line from a block element
class PageLine final : public PageElement {
  std::unique_ptr<TextBlock> block;

 public:
  PageLine(std::unique_ptr<TextBlock> block, const int16_t xPos, const int16_t yPos)
      : PageElement(xPos, yPos), block(std::move(block)) {}
  const TextBlock* getBlock() const { return block.get(); }
  bool serialize(HalFile& file) override;
  PageElementTag getTag() const override { return TAG_PageLine; }
};

// New PageImage class
class PageImage final : public PageElement {
  std::unique_ptr<ImageBlock> imageBlock;

 public:
  PageImage(std::unique_ptr<ImageBlock> block, const int16_t xPos, const int16_t yPos)
      : PageElement(xPos, yPos), imageBlock(std::move(block)) {}
  bool serialize(HalFile& file) override;
  PageElementTag getTag() const override { return TAG_PageImage; }
  const ImageBlock& getImageBlock() const { return *imageBlock; }
};

class PageHorizontalRule final : public PageElement {
  uint16_t width;
  uint8_t thickness;

 public:
  PageHorizontalRule(uint16_t width, uint8_t thickness, const int16_t xPos, const int16_t yPos)
      : PageElement(xPos, yPos), width(width), thickness(thickness) {}

  bool serialize(HalFile& file) override;
  PageElementTag getTag() const override { return TAG_PageHorizontalRule; }
};

// An initial letter spanning several lines, drawn scaled up from a font's glyph.
// yPos is the baseline of the last spanned line.
class PageDropCap final : public PageElement {
 public:
  static constexpr size_t MAX_TEXT_BYTES = 12;  // leading punctuation plus the letter

 private:
  int32_t fontId;
  uint16_t scale256;
  EpdFontFamily::Style style;
  char text[MAX_TEXT_BYTES + 1] = {};

 public:
  PageDropCap(int32_t fontId, uint16_t scale256, EpdFontFamily::Style style, const char* utf8, int16_t xPos,
              int16_t yPos);
  const char* getText() const { return text; }
  bool serialize(HalFile& file) override;
  PageElementTag getTag() const override { return TAG_PageDropCap; }
};

// A CSS border and/or background shade around a block element's slice on this page.
// Sides split off by a page break have zero width.
class PageBorderBox final : public PageElement {
  uint16_t width;
  uint16_t height;
  CssBorderSide sides[4];  // top, right, bottom, left
  bool shaded;

 public:
  PageBorderBox(uint16_t width, uint16_t height, const CssBorderSide (&sides)[4], bool shaded, int16_t xPos,
                int16_t yPos)
      : PageElement(xPos, yPos),
        width(width),
        height(height),
        sides{sides[0], sides[1], sides[2], sides[3]},
        shaded(shaded) {}
  bool serialize(HalFile& file) override;
  PageElementTag getTag() const override { return TAG_PageBorderBox; }
};

#endif

class Page;

// Value views borrow the Page. Word/path spans remain valid until it is destroyed.
class PageElementView {
  const Page* page;
  uint16_t index;
  PageElementTag tag;
  XpPageElement fields() const;

 public:
  int16_t xPos;
  int16_t yPos;
  PageElementView(const Page& page, uint16_t index);
  PageElementTag getTag() const { return tag; }
  TextBlock textBlock() const;
  ImageBlock imageBlock() const;
  std::string_view dropCapText() const;
#ifdef XP_PAGE_CODEC_TEST
  bool serialize(HalFile& file) const;
#endif
};

class Page {
  friend class PageElementView;
  friend class HtmlPages;
  uint8_t* arena = nullptr;
  size_t arenaSize = 0;
  XpPageInfo info{};
  struct ElementData {
    XpPagePosition position;
    union {
      TextBlock::ViewData line;
      struct {
        XpPageSpan path, source;
        int16_t width, height;
      } image;
      struct {
        uint16_t width;
        uint8_t thickness;
      } rule;
      struct {
        XpPageSpan text;
        int32_t font;
        uint16_t scale;
        uint8_t style;
      } cap;
      struct {
        uint16_t width, height;
        uint8_t sides[8], shaded;
      } border;
    };
    ElementData() : position{}, line{} {}
  };
  enum class Ownership : uint8_t { Native, Borrowed, Transferred };
  Ownership ownership = Ownership::Native;
  union Backing {
    ElementData* views = nullptr;
    struct {
      void* owner;
      void (*destroy)(void*);
    } transferred;
  } storage{};
  static size_t allocationSize(size_t arenaBytes, size_t elements);
  static std::unique_ptr<Page> allocate(const XpPageInfo& info);
  bool resolveViews();
#ifdef XP_PAGE_CODEC_TEST
  std::vector<FootnoteEntry> footnotes;
  std::vector<PageLink> links;
#endif

 public:
  Page() = default;
  // Borrows an already validated Rust arena; no decoded view table or byte copy.
  struct Borrowed {};
  Page(Borrowed, const uint8_t* arena, size_t size, uint32_t visibleOffset);
  ~Page();
  // Called only after the complete child construction transaction succeeds.
  void adopt(void* owner, void (*destroy)(void*));
  Page(const Page&) = delete;
  Page& operator=(const Page&) = delete;
  Page(Page&&) = delete;
  Page& operator=(Page&&) = delete;
  // The header and trailing arena share the allocation owned by unique_ptr<Page>.
  static void operator delete(void* p) noexcept { ::operator delete(p); }
  size_t elementCount() const {
#ifdef XP_PAGE_CODEC_TEST
    if (!arena) return elements.size();
#endif
    return info.elements;
  }
  size_t footnoteCount() const {
#ifdef XP_PAGE_CODEC_TEST
    if (!arena) return footnotes.size();
#endif
    return info.footnotes;
  }
  size_t linkCount() const {
#ifdef XP_PAGE_CODEC_TEST
    if (!arena) return links.size();
#endif
    return info.links;
  }
  PageElementView element(uint16_t index) const { return PageElementView(*this, index); }
  void footnote(uint16_t index, FootnoteEntry& out) const;
  void link(uint16_t index, PageLink& out) const;
  static std::unique_ptr<Page> load(HalFile& file, size_t bytes, uint32_t visibleOffset = 0);
  // Copies validated bytes into the owned arena; does not retain the input span.
  static std::unique_ptr<Page> fromBytes(const uint8_t* bytes, size_t size, uint32_t visibleOffset = 0);
  // Allocation bound for line-only pages without ruby; SIZE_MAX on overflow.
  static size_t plainLineAllocationSize(size_t encodedBytes, size_t lines);

  // the list of block index and line numbers on this page
#ifdef XP_PAGE_CODEC_TEST
  std::vector<std::unique_ptr<PageElement>> elements;
#endif
  static constexpr uint16_t MAX_FOOTNOTES_PER_PAGE = 16;
  static constexpr uint16_t MAX_LINKS_PER_PAGE = 32;

  // Zero-based visible-codepoint offset where this page starts. Not part of the serialized page
  // body (it lives in the section's visible-offset LUT); Section::loadPage* fills it in from the
  // build LUT or the on-disk LUT while the page file is already open, so the reader can persist
  // progress without a second section-file open per page turn.
  uint32_t visibleTextOffset = 0;

#ifdef XP_PAGE_CODEC_TEST
  void addFootnote(const char* number, const char* href) {
    if (footnotes.size() >= MAX_FOOTNOTES_PER_PAGE) return;  // Cap per-page footnotes
    FootnoteEntry entry;
    strncpy(entry.number, number, sizeof(entry.number) - 1);
    entry.number[sizeof(entry.number) - 1] = '\0';
    strncpy(entry.href, href, sizeof(entry.href) - 1);
    entry.href[sizeof(entry.href) - 1] = '\0';
    footnotes.push_back(entry);
  }

  bool addLink(const char* href, int16_t x, int16_t y, int16_t width, int16_t height) {
    if (!href || width <= 0 || height <= 0 || links.size() >= MAX_LINKS_PER_PAGE) {
      return false;
    }
    const size_t hrefLen = strnlen(href, sizeof(PageLink::href));
    if (hrefLen == 0 || hrefLen == sizeof(PageLink::href)) {
      return false;
    }
    links.emplace_back();
    auto& link = links.back();
    memcpy(link.href, href, hrefLen + 1);
    link.x = x;
    link.y = y;
    link.width = width;
    link.height = height;
    return true;
  }

#endif

  bool canScanScreenText(const GfxRenderer& renderer, int fontId) const;
  bool render(GfxRenderer& renderer, int fontId, int xOffset, int yOffset) const;
#if defined(XP_PAGE_CODEC_TEST) || defined(XP_EPUB_PAGE_OWNER_TEST)
  /* Host codec fixtures use the same Rust painter: renderImages uses mode 1 (images only);
   * renderWithImagePlaceholders uses mode 2 (all elements with image placeholders). */
  void renderModeForTest(GfxRenderer& renderer, int fontId, int x, int y, uint8_t mode) const;
  void renderImages(GfxRenderer& renderer, int fontId, int x, int y) const {
    renderModeForTest(renderer, fontId, x, y, 1);
  }
  void renderWithImagePlaceholders(GfxRenderer& renderer, int fontId, int x, int y) const {
    renderModeForTest(renderer, fontId, x, y, 2);
  }
  bool serialize(HalFile& file) const;
#endif

  bool hasImages() const;
  std::span<const uint8_t> sourceBytes() const { return {arena, arenaSize}; }
  bool getImageBoundingBox(int16_t& outX, int16_t& outY, int16_t& outW, int16_t& outH) const;
};

#if __SIZEOF_POINTER__ == 4
// Keep native Page headers and transferred facades at the accounted size.
static_assert(sizeof(Page) == 40);
#endif

// Reusable bounded wire buffer. Each finished Page owns one independent allocation.
class LinePageBuilder {
  std::unique_ptr<uint8_t[]> bytes;
  size_t capacity;
  XpPageBuilder state{};
  bool valid = false;

 public:
  // Packed text includes word NULs; rubyBytes excludes length prefixes.
  // Optional metadata applies to every line. Returns SIZE_MAX on overflow.
  static size_t capacityForLines(size_t lines, size_t words, size_t textBytes, bool focus = false, bool fonts = false,
                                 size_t rubyBytes = 0);
  explicit LinePageBuilder(size_t capacity);
  bool reset();
  bool addLine(const XpParaLine& line, int16_t x, int16_t y);
  std::unique_ptr<Page> finish();
};
