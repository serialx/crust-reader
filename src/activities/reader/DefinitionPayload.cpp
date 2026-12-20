#include "DefinitionPayload.h"

#include <GfxRenderer.h>
#include <HalMemory.h>
#include <Logging.h>
#include <Memory.h>
#include <Utf8.h>

#include <algorithm>
#include <cassert>
#include <cstdio>
#include <new>

#include "CrossPointSettings.h"
#include "components/UITheme.h"
#include "util/Dictionary.h"
static_assert(sizeof(DefinitionPayload) <= sizeof(XpDefinitionPayloadStorage));
static_assert(alignof(DefinitionPayload) <= alignof(XpDefinitionPayloadStorage));
#if UINTPTR_MAX == UINT32_MAX
static_assert(sizeof(DefinitionPayload) == 172);
static_assert(sizeof(DefinitionPayload::Slot) == 80);
static_assert(sizeof(XpDefinitionNativeTransfer) == 12);
#endif
DefinitionPayload& DefinitionPayload::get(XpDefinitionPayloadStorage* storage) {
  return *std::launder(reinterpret_cast<DefinitionPayload*>(storage));
}
const DefinitionPayload& DefinitionPayload::get(const XpDefinitionPayloadStorage* storage) {
  return *std::launder(reinterpret_cast<const DefinitionPayload*>(storage));
}
DefinitionPayload::Slot& DefinitionPayload::slot(uint8_t index) {
  assert(index < 2);
  return slots[index];
}
const DefinitionPayload::Slot& DefinitionPayload::slot(uint8_t index) const {
  assert(index < 2);
  return slots[index];
}
void DefinitionPayload::Slot::releasePayload() {
  text.emplace<std::string>();
  pages = HtmlPages{};
  std::vector<Line>{}.swap(lines);
}
namespace {

// Longest measurable/drawable span. Wrapped lines stay under the screen width
// (far below this); only pathological unbreakable tokens are split at this cap.
constexpr size_t MAX_LINE_BYTES = 191;
constexpr size_t HEAP_HEADROOM = 8 * 1024;

}  // namespace

bool DefinitionPayload::reserveLines(Slot& next, const size_t count) {
  if (next.lines.capacity() >= count) return true;
  const size_t bytes = count * sizeof(Line);
  const auto heap = HalMemory::getDefaultHeap();
  if (heap.largestBlockBytes < bytes || heap.freeBytes < bytes + HEAP_HEADROOM) {
    LOG_ERR("DICT", "Low heap for wrapped lines (%u bytes)", static_cast<unsigned>(bytes));
    return false;
  }
  next.lines.reserve(count);
  return true;
}

static XpAppText definitionText(XpDefinitionPayloadStorage* storage, uint8_t index) {
  const auto text = DefinitionPayload::get(storage).slot(index).textView();
  return {reinterpret_cast<const uint8_t*>(text.data()), text.size()};
}

const XpDefinitionStorage XP_DEFINITION_STORAGE = {
    .text = definitionText,
    .pages = [](XpDefinitionPayloadStorage* storage, uint8_t index) -> void* {
      return &DefinitionPayload::get(storage).slot(index).pages;
    },
    .begin = [](XpDefinitionPayloadStorage* storage, uint8_t index, size_t length) -> XpAppText {
      auto& slot = DefinitionPayload::get(storage).slot(index);
      if (length < slot.textView().size()) {
        if (auto* buffer = std::get_if<DictionaryBuffer>(&slot.text)) {
          buffer->resize(length);
        } else {
          std::get<std::string>(slot.text).resize(length);
        }
      }
      slot.lines.clear();
      if (!DefinitionPayload::reserveLines(slot, length / 32 + 8)) return {};
      return definitionText(storage, index);
    },
    .append =
        [](XpDefinitionPayloadStorage* storage, uint8_t index, uint32_t start, uint16_t length, bool bold) {
          auto& slot = DefinitionPayload::get(storage).slot(index);
          auto& lines = slot.lines;
          if (lines.size() == lines.capacity() && !DefinitionPayload::reserveLines(slot, lines.capacity() * 2))
            return false;
          lines.push_back({start, length, bold});
          return true;
        },
    .finish = [](XpDefinitionPayloadStorage* storage, uint8_t index, int32_t perPage) -> int32_t {
      auto& slot = DefinitionPayload::get(storage).slot(index);
      if (!perPage) {
        slot.lines.clear();
        return 0;
      }
      slot.linesPerPage = perPage;
      while (!slot.lines.empty() && !slot.lines.back().len) slot.lines.pop_back();
      return slot.totalPages();
    },
};

XpDefinitionSelectionView DefinitionPayload::selectionView(XpDefinitionPayloadStorage* storage) {
  auto& payload = get(storage);
  const auto& content = payload.slots[0];
  return {definitionText(storage, 0), content.lines.data(), content.lines.size(), content.linesPerPage,
          &payload.selectionPages};
}

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3 && !XP_STRIP_RENDER && !defined(XP_APP_TEST)
// Encode each original drawText call as one run, preserving its kerning, spacing and style.
std::unique_ptr<Page> DefinitionPayload::bandPlainPage(const GfxRenderer& renderer, int fontId, int page) const {
  const Slot& slot = slots[0];
  const int first = page * slot.linesPerPage;
  const int end = std::min(first + slot.linesPerPage, static_cast<int>(slot.lines.size()));
  const auto text = slot.textView();
  const auto length = [&](const Line& l) {
    return utf8SafeTruncateBuffer(text.data() + l.start, std::min<size_t>(l.len, MAX_LINE_BYTES));
  };
  size_t count = 0, total = 0;
  for (int n = first; n < end; ++n) {
    if (!slot.lines[n].len) continue;
    ++count;
    total += length(slot.lines[n]) + 1;
  }
  const auto capacity = LinePageBuilder::capacityForLines(count, count, total);
  if (capacity > 8192 || Page::plainLineAllocationSize(capacity, count) > 8192) return {};
  LinePageBuilder builder(capacity);
  if (!builder.reset()) return {};
  const auto lineHeight = renderer.getLineHeight(fontId, SETTINGS.getReaderLineCompression());
  for (int n = first; n < end; ++n) {
    const auto& span = slot.lines[n];
    if (!span.len) continue;
    const size_t size = length(span);
    char run[MAX_LINE_BYTES + 1];
    memcpy(run, text.data() + span.start, size);
    run[size] = 0;
    const uint16_t offset = 0;
    const int16_t position = 0;
    const uint32_t range[2] = {span.start, static_cast<uint32_t>(span.start + size)};
    const uint8_t style = span.bold ? EpdFontFamily::BOLD : EpdFontFamily::REGULAR;
    XpParaBlock block{};
    XpParaLine line{};
    line.text = {reinterpret_cast<const uint8_t*>(run), static_cast<uint32_t>(size + 1)};
    line.offsets = &offset;
    line.positions = &position;
    line.styles = &style;
    line.sources = range;
    line.count = 1;
    line.block = &block;
    line.paragraph_start = UINT16_MAX;
    if (!builder.addLine(line, 0, (n - first) * lineHeight)) return {};
  }
  return builder.finish();
}
#endif

void DefinitionPayload::drawHeader(const GfxRenderer& renderer, XpUiRect bounds, int page, int pages) const {
  char counter[16]{};
  if (pages > 1) snprintf(counter, sizeof(counter), "%d/%d", page + 1, pages);
  GUI.drawHeader(renderer, Rect{bounds.x, bounds.y, bounds.w, bounds.h}, slots[0].headword.c_str(),
                 counter[0] ? counter : nullptr);
}

uint8_t DefinitionPayload::constructPlain(XpDefinitionPayloadStorage* storage, XpAppText title, uint32_t length,
                                          XpEpubDefinitionFill fill, void* context) {
  std::string text;
  text.resize(length);
  if (!fill(context, reinterpret_cast<uint8_t*>(text.data()), length)) return 0;
  auto* payload = ::new (storage) DefinitionPayload;
  payload->slots[0].headword.assign(title.len ? reinterpret_cast<const char*>(title.data) : "", title.len);
  payload->slots[0].text = std::move(text);
  return 1;
}
uint8_t DefinitionPayload::constructNative(XpDefinitionPayloadStorage* storage, XpDefinitionNativeTransfer* transfer,
                                           uint8_t* html) {
  auto* payload = ::new (storage) DefinitionPayload;
  if (transfer->kind != XpDefinitionNativeTransfer::TextKind::Bytes) payload->slots[0].headword = *transfer->title;
  switch (transfer->kind) {
    case XpDefinitionNativeTransfer::TextKind::Bytes: {
      const auto* labels = transfer->labels;
      payload->slots[0].headword.assign(reinterpret_cast<const char*>(labels[0].data), labels[0].len);
      auto& body = payload->slots[0].text.emplace<DictionaryBuffer>();
      if (!body.reserve(labels[1].len)) {
        LOG_ERR("DETAILS", "OOM: description (%zu bytes)", labels[1].len + 1);
        std::destroy_at(payload);
        return 0;
      }
      if (labels[1].len) body.append(reinterpret_cast<const char*>(labels[1].data), labels[1].len);
      break;
    }
    case XpDefinitionNativeTransfer::TextKind::Copy:
      payload->slots[0].text = *transfer->text.copy;
      break;
    case XpDefinitionNativeTransfer::TextKind::Move:
      payload->slots[0].text = std::move(*transfer->text.move);
      break;
  }
  *html = transfer->html;
  return 1;
}
