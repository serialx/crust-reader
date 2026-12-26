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

namespace readerLookup {
namespace {
struct Lookup {
  Dictionary dictionary;
  std::string query;
  DictionaryBuffer definition;
  std::string headword;
  explicit Lookup(XpAppText text) : query(text.len ? reinterpret_cast<const char*>(text.data) : "", text.len) {}
};
static_assert(sizeof(Lookup) <= sizeof(XpEpubLookupStorage));
static_assert(alignof(Lookup) <= alignof(XpEpubLookupStorage));
#if UINTPTR_MAX == UINT32_MAX
static_assert(sizeof(Lookup) == 348);
#endif
Lookup& get(XpEpubLookupStorage* storage) { return *std::launder(reinterpret_cast<Lookup*>(storage)); }
void indexYield(void*) { vTaskDelay(1); }

}  // namespace

void init(XpEpubLookupStorage* storage, XpAppText query) { ::new (static_cast<void*>(storage)) Lookup(query); }
void drop(XpEpubLookupStorage* storage) { std::destroy_at(&get(storage)); }
XpDictionaryRequest open(XpEpubLookupStorage* storage) {
  return get(storage).dictionary.request(SETTINGS.dictionaryName);
}
XpDictionaryRequest index(XpEpubLookupStorage* storage) {
  auto request = get(storage).dictionary.request();
  request.yieldFn = indexYield;
  return request;
}
XpDictionaryRequest find(XpEpubLookupStorage* storage) {
  auto& lookup = get(storage);
  return lookup.dictionary.request(lookup.query.c_str(), &lookup.definition, &lookup.headword);
}
void discard(XpEpubLookupStorage* storage) {
  auto& lookup = get(storage);
  std::string{}.swap(lookup.headword);
  lookup.definition = {};
}
uint8_t payloadLookup(XpDefinitionPayloadStorage* storage, XpEpubLookupStorage* source, XpAppTextSink sink,
                      void* context, uint8_t* html) {
  auto& lookup = get(source);
  if (!sink(context, {reinterpret_cast<const uint8_t*>(lookup.query.data()), lookup.query.size()})) return 0;
  auto* payload = ::new (storage) DefinitionPayload;
  payload->slots[0].headword = std::move(lookup.headword);
  payload->slots[0].text = std::move(lookup.definition);
  std::string{}.swap(lookup.query);
  *html = lookup.dictionary.definitionsAreHtml();
  return 1;
}
XpDictionaryRequest payloadFind(XpDefinitionPayloadStorage* storage, uint8_t slot, XpEpubLookupStorage* source,
                                XpAppText query) {
  auto& payload = DefinitionPayload::get(storage).slot(slot);
  auto& text = payload.text.emplace<DictionaryBuffer>();
  return get(source).dictionary.request(query.len ? reinterpret_cast<const char*>(query.data) : "", &text,
                                        &payload.headword);
}

void popupLayout(const GfxRenderer& renderer, XpUiDictionaryPopup* out) {
  const auto& metrics = UITheme::getInstance().getMetrics();
  *out = {{0, 0, static_cast<int16_t>(renderer.getScreenWidth()), static_cast<int16_t>(renderer.getScreenHeight())},
          UI_12_FONT_ID,
          static_cast<int16_t>(metrics.popupMarginX),
          static_cast<int16_t>(metrics.popupMarginY),
          static_cast<int16_t>(metrics.popupFrameThickness),
          static_cast<int16_t>(metrics.popupCornerRadius),
          static_cast<int16_t>(metrics.popupTextBaselineOffsetY),
          metrics.popupTopOffsetRatio,
          static_cast<uint8_t>(metrics.popupTextBold),
          static_cast<uint8_t>(metrics.popupTextInverted),
          {0, 0}};
}
}  // namespace readerLookup

namespace {
struct VocabularySeries {
  char name[160];
  uint32_t length;
  float index;
};
static_assert(sizeof(VocabularySeries) == 168);

std::string_view vocabularyText(XpAppText text) { return {reinterpret_cast<const char*>(text.data), text.len}; }
}  // namespace

extern "C" bool xp_vocabulary_enabled() { return SETTINGS.vocabularyHistoryEnabled != 0; }

extern "C" void xp_vocabulary_append(XpEpubLookupStorage* storage, XpAppText title, XpAppText author, XpAppText chapter,
                                     uint16_t spine, uint16_t page, uint32_t offset, const VocabularySeries* series) {
  const auto& lookup = readerLookup::get(storage);
  VocabularyContext context;
  context.title = vocabularyText(title);
  context.author = vocabularyText(author);
  context.chapter = vocabularyText(chapter);
  context.spine = spine;
  context.page = page;
  context.startOffset = offset;
  if (series) {
    context.series = {series->name, series->length};
    if (std::isfinite(series->index)) context.seriesIndex = series->index;
  }
  VocabularyStore::append(context, lookup.query, lookup.headword, lookup.definition.view(),
                          lookup.dictionary.definitionsAreHtml());
}

XpUiDefinitionLayout dictionaryUiDefinitionLayout(const GfxRenderer& renderer) {
  const auto& m = UITheme::getInstance().getMetrics();
  int top, right, bottom, left;
  renderer.getOrientedViewableTRBL(&top, &right, &bottom, &left);
  return {{0, 0, static_cast<int16_t>(renderer.getScreenWidth()), static_cast<int16_t>(renderer.getScreenHeight())},
          static_cast<int16_t>(top),
          static_cast<int16_t>(right),
          static_cast<int16_t>(bottom),
          static_cast<int16_t>(left),
          static_cast<int16_t>(m.topPadding),
          static_cast<int16_t>(m.headerHeight),
          static_cast<int16_t>(m.verticalSpacing),
          static_cast<int16_t>(m.contentSidePadding),
          static_cast<int16_t>(m.buttonHintsHeight),
          static_cast<int16_t>(m.sideButtonHintsWidth),
          static_cast<uint8_t>(renderer.getOrientation()),
          0,
          {0, 0}};
}

bool dictionaryUiPopup(const GfxRenderer& renderer, const char* message, XpUiCommand* commands, uint16_t capacity,
                       XpUiScene& scene) {
  const auto& m = UITheme::getInstance().getMetrics();
  const XpUiDictionaryPopup layout{
      {0, 0, static_cast<int16_t>(renderer.getScreenWidth()), static_cast<int16_t>(renderer.getScreenHeight())},
      UI_12_FONT_ID,
      static_cast<int16_t>(m.popupMarginX),
      static_cast<int16_t>(m.popupMarginY),
      static_cast<int16_t>(m.popupFrameThickness),
      static_cast<int16_t>(m.popupCornerRadius),
      static_cast<int16_t>(m.popupTextBaselineOffsetY),
      m.popupTopOffsetRatio,
      static_cast<uint8_t>(m.popupTextBold),
      static_cast<uint8_t>(m.popupTextInverted),
      {0, 0}};
  const XpUiMetrics metrics{
      const_cast<GfxRenderer*>(&renderer),
      [](void* p, int32_t font, const uint8_t* text, uint16_t length, uint8_t style) {
        const auto provider = static_cast<GfxRenderer*>(p)->textProvider();
        return xp_native_width(&provider, font, text, length, style, -1);
      },
      [](void* p, int32_t font) -> int32_t { return static_cast<GfxRenderer*>(p)->getLineHeight(font); }};
  const XpUiBuffer buffer{commands, nullptr, capacity, 0};
  return xp_ui_dictionary_popup(&layout, message, &metrics, &buffer, &scene) == 1;
}

namespace {
struct LookupView {  // cppcheck-suppress-begin unusedStructMember
  XpAppText word, headword, definition, title, author, series, chapter;
  float index;
  uint32_t offset;
  uint16_t page, spine;
  bool html;
};  // cppcheck-suppress-end unusedStructMember // Read by Rust through xp_notes_append in notes/mod.rs:242.
XpAppText view(std::string_view text) { return {reinterpret_cast<const uint8_t*>(text.data()), text.size()}; }
}  // namespace
extern "C" bool xp_notes_append(HalFile*, const LookupView*);

bool VocabularyStore::append(const VocabularyContext& c, std::string_view word, std::string_view headword,
                             std::string_view definition, bool html) {
  const LookupView data{view(word),     view(headword), view(definition), view(c.title),
                        view(c.author), view(c.series), view(c.chapter),  c.seriesIndex.value_or(NAN),
                        c.startOffset,  c.page,         c.spine,          html};
  HalFile file;
  return xp_notes_append(&file, &data);
}

extern "C" bool xp_notes_open(HalFile* file) {
  *file = Storage.open(VocabularyStore::FILE_PATH, O_RDWR | O_CREAT | O_AT_END);
  return bool(*file);
}
extern "C" size_t xp_notes_size(HalFile* file) { return file->fileSize(); }
extern "C" bool xp_notes_seek(HalFile* file, size_t offset) { return file->seek(offset); }
extern "C" int xp_notes_last(HalFile* file) { return file->read(); }
extern "C" bool xp_notes_read(HalFile* file, void* bytes, size_t n) {
  return file->read(bytes, n) == static_cast<int>(n);
}
extern "C" bool xp_notes_write(HalFile* file, const char* bytes, size_t n) { return file->write(bytes, n) == n; }
extern "C" bool xp_notes_truncate(HalFile* file, size_t n) { return file->truncate(n); }
extern "C" bool xp_notes_newline(HalFile* file) { return file->write(static_cast<uint8_t>('\n')) == 1; }
extern "C" bool xp_notes_close(HalFile* file) { return file->close(); }
extern "C" void xp_notes_log(const char* message) { LOG_ERR("VOCAB", "%s", message); }
extern "C" bool xp_notes_heap(size_t n) {
  const auto heap = HalMemory::getDefaultHeap();
  return heap.largestBlockBytes >= n + 1 && heap.freeBytes >= n + 8192;
}
extern "C" size_t xp_notes_index(float index, char* out) {
  snprintf(out, 32, "%.7g", static_cast<double>(index));
  return strlen(out);
}

const auto commit =
          [](XpDefinitionPayloadStorage* storage) {
            auto& payload = DefinitionPayload::get(storage);
            payload.slots[0] = std::move(payload.slots[1]);
          };
bool writeNormalizedXhtml(std::string_view html, HalFile& file) {
  return xp_dictionary_html(
      reinterpret_cast<const uint8_t*>(html.data()), html.size(), &file,
      [](void* ctx, const uint8_t* data, size_t size) { return static_cast<HalFile*>(ctx)->write(data, size); });
}
const auto child_definition_layout = [](XpUiDefinitionLayout* out, int32_t x, int32_t y) -> uint8_t {
        const bool headerBackHit = (x != -1 || y != -1) && HeaderBackTapTarget::containsUnpadded(x, y);
        *out = dictionaryUiDefinitionLayout(*target);
        return headerBackHit;
      };
const auto child_definition_headword = [](const XpDefinitionPayloadStorage* storage) -> XpAppText {
        const auto* title = DefinitionPayload::get(storage).slots[0].headword.c_str();
        return {reinterpret_cast<const uint8_t*>(title), strlen(title)};
      };
const auto child_dictionary_popup_layout = [](XpUiDictionaryPopup* out) { readerLookup::popupLayout(*target, out); };
