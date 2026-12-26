#include "Page.h"

Page::~Page() {
  switch (ownership) {
    case Ownership::Native:
    case Ownership::Borrowed:
      break;
    case Ownership::Transferred:
      storage.transferred.destroy(storage.transferred.owner);
      break;
  }
}

// Firmware retains dictionary page handles. Only host oracles build or decode native pages.
#ifndef ARDUINO
#include <GfxRenderer.h>
#include <Logging.h>
#include <Memory.h>
#include <Utf8.h>
#include <xp_book.h>

#include <cassert>

namespace {
void logPageDiagnostic(const XpPageDiagnostic& detail) {
  [[maybe_unused]] const unsigned a = detail.a, b = detail.b;
  switch (static_cast<XpPageDiagnosticEvent>(detail.event)) {
    case XP_PAGE_DIAG_NONE:
      break;
    case XP_PAGE_DIAG_WORD_COUNT:
      LOG_ERR("TXB", "Deserialization failed: word count %u exceeds maximum", a);
      break;
    case XP_PAGE_DIAG_TEXT_SIZE:
      LOG_ERR("TXB", "Deserialization failed: bad text size %u for %u words", a, b);
      break;
    case XP_PAGE_DIAG_RULE:
      LOG_ERR("PGE", "Deserialization failed: invalid horizontal rule metadata (width=%u thickness=%u)", a, b);
      break;
    case XP_PAGE_DIAG_DROP_CAP:
      LOG_ERR("PGE", "Deserialization failed: invalid drop cap");
      break;
    case XP_PAGE_DIAG_BORDER_STYLE:
      LOG_ERR("PGE", "Deserialization failed: invalid border style %u", a);
      break;
    case XP_PAGE_DIAG_EMPTY_BORDER:
      LOG_ERR("PGE", "Deserialization failed: empty border box");
      break;
    case XP_PAGE_DIAG_TAG:
      LOG_ERR("PGE", "Deserialization failed: Unknown tag %u", a);
      break;
    case XP_PAGE_DIAG_FOOTNOTE_COUNT:
      LOG_ERR("PGE", "Invalid footnote count %u", a);
      break;
    case XP_PAGE_DIAG_LINK_COUNT:
      LOG_ERR("PGE", "Invalid link count %u", a);
      break;
    case XP_PAGE_DIAG_FONT_FLAG:
      LOG_ERR("TXB", "Deserialization failed: bad word font flag %u", a);
      break;
    case XP_PAGE_DIAG_ARENA_READ:
      LOG_ERR("TXB", "Deserialization failed: arena read (%u bytes)", a);
      break;
    case XP_PAGE_DIAG_ARENA_LAYOUT:
      LOG_ERR("TXB", "Deserialization failed: corrupt text layout");
      break;
    case XP_PAGE_DIAG_WORD_OFFSET:
      LOG_ERR("TXB", "Deserialization failed: corrupt word offset %u", a);
      break;
    case XP_PAGE_DIAG_WORD_FONTS:
      LOG_ERR("TXB", "Deserialization failed: word fonts");
      break;
    case XP_PAGE_DIAG_FONT_SLOT:
      LOG_ERR("TXB", "Deserialization failed: bad word font slot %u", a);
      break;
    case XP_PAGE_DIAG_FOOTNOTE_READ:
      LOG_ERR("PGE", "Failed to read footnote %u", a);
      break;
    case XP_PAGE_DIAG_LINK_READ:
      LOG_ERR("PGE", "Failed to read link %u", a);
      break;
    case XP_PAGE_DIAG_LINK_GEOMETRY:
      LOG_ERR("PGE", "Invalid link geometry %u", a);
      break;
  }
  if (detail.element == 1) LOG_ERR("PGE", "Deserialization failed: null TextBlock");
}
}  // namespace

#ifdef XP_PAGE_CODEC_TEST
PageDropCap::PageDropCap(const int32_t fontId, const uint16_t scale256, const EpdFontFamily::Style style,
                         const char* utf8, const int16_t xPos, const int16_t yPos)
    : PageElement(xPos, yPos), fontId(fontId), scale256(scale256), style(style) {
  strncpy(text, utf8, MAX_TEXT_BYTES);
}

#endif

Page::Page(Borrowed, const uint8_t* bytes, const size_t size, const uint32_t visibleOffset)
    : arena(const_cast<uint8_t*>(bytes)), arenaSize(size), ownership(Ownership::Borrowed) {
  uint32_t decodedOffset = 0;
  [[maybe_unused]] const auto status = xp_page_info(arena, arenaSize, &info, &decodedOffset);
  assert(status == 0 && decodedOffset == visibleOffset);
  visibleTextOffset = visibleOffset;
}

void Page::adopt(void* owner, void (*destroy)(void*)) {
  assert(ownership == Ownership::Borrowed && owner && destroy);
  storage.transferred = {owner, destroy};
  ownership = Ownership::Transferred;
}

bool Page::render(GfxRenderer& renderer, const int fontId, const int x, const int y) const {
  const XpPagePaint request{fontId, x, y, 0, nullptr, nullptr, 0, 0};
  XpPageTarget target;
  renderer.pageTarget(target);
  const auto status = xp_page_paint(arena, arenaSize, &target, &request);
  if (status) LOG_ERR("GFX", "Invalid page render (%u)", static_cast<unsigned>(status));
  return status == 0;
}

#if defined(XP_PAGE_CODEC_TEST) || defined(XP_EPUB_PAGE_OWNER_TEST)
void Page::renderModeForTest(GfxRenderer& renderer, const int fontId, const int x, const int y,
                             const uint8_t mode) const {
  const XpPagePaint request{fontId, x, y, mode, nullptr, nullptr, 0, 0};
  XpPageTarget target;
  renderer.pageTarget(target);
  const auto status = xp_page_paint(arena, arenaSize, &target, &request);
  if (status) LOG_ERR("GFX", "Invalid page render (%u)", static_cast<unsigned>(status));
}
#endif

size_t Page::allocationSize(const size_t arenaBytes, const size_t elements) {
  return xp_book_page_allocation(sizeof(Page), arenaBytes, alignof(ElementData), elements, sizeof(ElementData));
}

size_t Page::plainLineAllocationSize(const size_t encodedBytes, const size_t lines) {
  return allocationSize(xp_page_plain_line_arena_capacity(encodedBytes, lines), lines);
}

std::unique_ptr<Page> Page::allocate(const XpPageInfo& info) {
  const size_t bytes = allocationSize(info.arena_size, info.elements);
  if (bytes == SIZE_MAX) return nullptr;
  const size_t viewOffset = bytes - info.elements * sizeof(ElementData);
  // Page owns the header and trailing records; its unsized delete matches this allocation.
  void* allocation = ::operator new(bytes, std::nothrow);
  if (!allocation) {
    LOG_ERR("PGE", "Deserialization failed: could not allocate Page");
    return nullptr;
  }
  std::unique_ptr<Page> page(::new (allocation) Page);
  page->arena = static_cast<uint8_t*>(allocation) + sizeof(Page);
  page->arenaSize = info.arena_size;
  page->storage.views = reinterpret_cast<ElementData*>(static_cast<uint8_t*>(allocation) + viewOffset);
  page->info = info;
  return page;
}

bool Page::resolveViews() {
  for (uint16_t i = 0; i < info.elements; ++i) {
    auto& view = *new (&storage.views[i]) ElementData{};
    view.position = xp_page_position(arena, arenaSize, i);
    if (!view.position.tag) return false;
    if (view.position.tag == TAG_PageLine) {
      if (!TextBlock::resolveView(arena, arenaSize, i, view.line)) return false;
      continue;
    }
    XpPageElement value{};
    if (xp_page_element(arena, arenaSize, i, &value)) return false;
    const auto* v = value.record.values;
    switch (view.position.tag) {
      case TAG_PageImage:
        view.image = {value.first, value.second, value.width, value.height};
        break;
      case TAG_PageHorizontalRule:
        view.rule = {static_cast<uint16_t>(v[2]), static_cast<uint8_t>(v[3])};
        break;
      case TAG_PageDropCap:
        view.cap = {value.first, static_cast<int32_t>(v[2]), static_cast<uint16_t>(v[3]), static_cast<uint8_t>(v[4])};
        break;
      case TAG_PageBorderBox:
        view.border.width = v[2];
        view.border.height = v[3];
        for (size_t j = 0; j < 8; ++j) view.border.sides[j] = v[4 + j];
        view.border.shaded = v[12];
        break;
    }
  }
  return true;
}

std::unique_ptr<Page> Page::load(HalFile& file, const size_t bytes, const uint32_t visibleOffset) {
  const size_t start = file.position();
  if (bytes < 6 || start > file.size() || bytes > file.size() - start) return nullptr;
  struct Input {
    HalFile& file;
    size_t start;
  } input{file, start};
  const auto read = [](void* context, size_t offset, uint8_t* data, size_t len) -> uint8_t {
    auto& in = *static_cast<Input*>(context);
    return in.file.seek(in.start + offset) && in.file.read(data, len) == len;
  };
  XpPageInfo sized{};
  XpPageDiagnostic detail{};
  if (xp_page_probe_diagnostic(&input, read, bytes, &sized, &detail)) {
    logPageDiagnostic(detail);
    return nullptr;
  }
  auto page = allocate(sized);
  if (!page) return nullptr;
  const size_t offset = sized.arena_size - sized.consumed;
  if (!file.seek(start) || file.read(page->arena + offset, sized.consumed) != sized.consumed ||
      xp_page_decode_in_place_diagnostic(page->arena, page->arenaSize, offset, sized.consumed, visibleOffset,
                                         &page->info, &detail) ||
      page->info.elements != sized.elements || !page->resolveViews()) {
    logPageDiagnostic(detail);
    return nullptr;
  }
  page->visibleTextOffset = visibleOffset;
  return page;
}

std::unique_ptr<Page> Page::fromBytes(const uint8_t* bytes, const size_t size, const uint32_t visibleOffset) {
  XpPageInfo info{};
  XpPageDiagnostic detail{};
  if (xp_page_arena_size_diagnostic(bytes, size, &info, &detail)) {
    logPageDiagnostic(detail);
    return nullptr;
  }
  auto page = allocate(info);
  if (!page ||
      xp_page_decode_diagnostic(bytes, size, visibleOffset, page->arena, page->arenaSize, &page->info, &detail) ||
      !page->resolveViews()) {
    logPageDiagnostic(detail);
    return nullptr;
  }
  page->visibleTextOffset = visibleOffset;
  return page;
}

void Page::footnote(const uint16_t index, FootnoteEntry& out) const {
#ifdef XP_PAGE_CODEC_TEST
  if (!arena) {
    out = footnotes[index];
    return;
  }
#endif
  XpPageSpan number{}, href{};
  if (xp_page_footnote(arena, arenaSize, index, &number, &href)) {
    out = {};
    return;
  }
  memcpy(out.number, number.data, sizeof(out.number));
  memcpy(out.href, href.data, sizeof(out.href));
}

void Page::link(const uint16_t index, PageLink& out) const {
#ifdef XP_PAGE_CODEC_TEST
  if (!arena) {
    out = links[index];
    return;
  }
#endif
  XpPageLink view{};
  if (xp_page_link(arena, arenaSize, index, &view)) {
    out = {};
    return;
  }
  memcpy(out.href, view.href.data, sizeof(out.href));
  out.x = view.x;
  out.y = view.y;
  out.width = view.width;
  out.height = view.height;
}

PageElementView::PageElementView(const Page& owner, const uint16_t index) : page(&owner), index(index) {
#ifdef XP_PAGE_CODEC_TEST
  if (!page->arena) {
    const auto& e = *page->elements[index];
    tag = e.getTag();
    xPos = e.xPos;
    yPos = e.yPos;
    return;
  }
#endif
  const auto e = page->ownership == Page::Ownership::Native ? page->storage.views[index].position
                                                            : xp_page_position(page->arena, page->arenaSize, index);
  tag = static_cast<PageElementTag>(e.tag);
  xPos = e.x;
  yPos = e.y;
}

XpPageElement PageElementView::fields() const {
  XpPageElement value{};
  if (page->ownership != Page::Ownership::Native) {
    xp_page_element(page->arena, page->arenaSize, index, &value);
    return value;
  }
  const auto& view = page->storage.views[index];
  value.tag = tag;
  auto* v = value.record.values;
  v[0] = static_cast<uint32_t>(xPos);
  v[1] = static_cast<uint32_t>(yPos);
  switch (tag) {
    case TAG_PageImage:
      value.first = view.image.path;
      value.second = view.image.source;
      value.width = view.image.width;
      value.height = view.image.height;
      break;
    case TAG_PageHorizontalRule:
      value.record.kind = XP_SEC_RULE;
      v[2] = view.rule.width;
      v[3] = view.rule.thickness;
      break;
    case TAG_PageDropCap:
      value.record.kind = XP_SEC_DROP_CAP;
      value.first = view.cap.text;
      v[2] = view.cap.font;
      v[3] = view.cap.scale;
      v[4] = view.cap.style;
      v[5] = view.cap.text.len;
      break;
    case TAG_PageBorderBox:
      value.record.kind = XP_SEC_BORDER;
      v[2] = view.border.width;
      v[3] = view.border.height;
      for (size_t i = 0; i < 8; ++i) v[4 + i] = view.border.sides[i];
      v[12] = view.border.shaded;
      break;
    case TAG_PageLine:
      break;
  }
  return value;
}

TextBlock PageElementView::textBlock() const {
#ifdef XP_PAGE_CODEC_TEST
  if (!page->arena)
    return TextBlock(TextBlock::View{}, *static_cast<const PageLine&>(*page->elements[index]).getBlock());
#endif
  if (page->ownership == Page::Ownership::Native)
    return TextBlock(TextBlock::View{}, page->arena, page->storage.views[index].line);
  TextBlock::ViewData data{};
  TextBlock::resolveView(page->arena, page->arenaSize, index, data);
  return TextBlock(TextBlock::View{}, page->arena, data);
}

ImageBlock PageElementView::imageBlock() const {
#ifdef XP_PAGE_CODEC_TEST
  if (!page->arena)
    return ImageBlock(ImageBlock::View{}, static_cast<const PageImage&>(*page->elements[index]).getImageBlock());
#endif
  const auto& e = fields();
  return ImageBlock(ImageBlock::View{}, {reinterpret_cast<const char*>(e.first.data), e.first.len},
                    {reinterpret_cast<const char*>(e.second.data), e.second.len}, e.width, e.height);
}

bool Page::hasImages() const {
#ifdef XP_PAGE_CODEC_TEST
  if (!arena) {
    for (uint16_t i = 0; i < elementCount(); ++i)
      if (element(i).getTag() == TAG_PageImage) return true;
    return false;
  }
#endif
  return xp_book_page_images(arena, arenaSize, nullptr, nullptr);
}

bool Page::getImageBoundingBox(int16_t& x, int16_t& y, int16_t& w, int16_t& h) const {
#ifdef XP_PAGE_CODEC_TEST
  if (!arena) {
    bool found = false;
    int16_t minX = INT16_MAX, minY = INT16_MAX, maxX = INT16_MIN, maxY = INT16_MIN;
    for (uint16_t i = 0; i < elementCount(); ++i) {
      const auto e = element(i);
      if (e.getTag() != TAG_PageImage) continue;
      const auto img = e.imageBlock();
      const int16_t right = e.xPos + img.getWidth(), bottom = e.yPos + img.getHeight();
      minX = std::min(minX, e.xPos);
      minY = std::min(minY, e.yPos);
      maxX = std::max(maxX, right);
      maxY = std::max(maxY, bottom);
      found = true;
    }
    if (found) {
      x = minX;
      y = minY;
      w = maxX - minX;
      h = maxY - minY;
    }
    return found;
  }
#endif
  int16_t bounds[4];
  uint8_t found = 0;
  if (xp_page_image_bounds(arena, arenaSize, bounds, &found) || !found) return false;
  x = bounds[0];
  y = bounds[1];
  w = bounds[2];
  h = bounds[3];
  return true;
}

std::string_view PageElementView::dropCapText() const {
#ifdef XP_PAGE_CODEC_TEST
  if (!page->arena) return static_cast<const PageDropCap&>(*page->elements[index]).getText();
#endif
  const auto& e = fields();
  return {reinterpret_cast<const char*>(e.first.data), e.first.len};
}

size_t LinePageBuilder::capacityForLines(const size_t lines, const size_t words, const size_t textBytes,
                                         const bool focus, const bool fonts, const size_t rubyBytes) {
  return xp_page_line_capacity(lines, words, textBytes, focus, fonts, rubyBytes);
}

LinePageBuilder::LinePageBuilder(const size_t capacity)
    : bytes(makeUniqueNoThrow<uint8_t[]>(capacity)), capacity(capacity) {
  if (!bytes) LOG_ERR("PGE", "OOM: line page buffer %u bytes", static_cast<unsigned>(capacity));
  reset();
}

bool LinePageBuilder::reset() {
  valid = bytes && xp_page_builder_init(&state, bytes.get(), capacity) == 0;
  return valid;
}

bool LinePageBuilder::addLine(const XpParaLine& line, const int16_t x, const int16_t y) {
  if (!valid) return false;
  valid = xp_page_builder_line(&state, x, y, &line) == 0;
  if (!valid) LOG_ERR("PGE", "Line page exceeds %u byte buffer or has invalid data", static_cast<unsigned>(capacity));
  return valid;
}

std::unique_ptr<Page> LinePageBuilder::finish() {
  size_t size = 0;
  if (!valid || xp_page_builder_finish(&state, &size)) return nullptr;
  return Page::fromBytes(bytes.get(), size);
}
#endif
