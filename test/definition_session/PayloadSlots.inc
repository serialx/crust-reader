// Construction always targets slot 0. To challenge slot 1 with each owner,
// stage a second constructor's result there, then use the firmware commit leaf.
static XpAppText spanOf(const std::string& text) {
  return {reinterpret_cast<const uint8_t*>(text.data()), text.size()};
}
static std::string_view viewOf(XpAppText text) { return {reinterpret_cast<const char*>(text.data), text.len}; }
using Kind = XpDefinitionNativeTransfer::TextKind;

static void construct(XpDefinitionPayloadStorage& storage, Kind kind, const std::string& title,
                      const std::string& source, bool styled) {
  std::string text = source;
  const XpAppText labels[] = {spanOf(title), spanOf(text)};
  XpDefinitionNativeTransfer request{};
  request.kind = kind;
  request.html = styled;
  if (kind == Kind::Bytes) {
    request.labels = labels;
  } else {
    request.title = &title;
    if (kind == Kind::Move)
      request.text.move = &text;
    else
      request.text.copy = &text;
  }
  uint8_t html = !styled;
  assert(DefinitionPayload::constructNative(&storage, &request, &html));
  assert(html == styled);
  if (kind != Kind::Move) text.assign(text.size(), '!');
  assert(viewOf(headword(&storage)) == title);
  assert(viewOf(XP_DEFINITION_STORAGE.text(&storage, 0)) == source);
}

static void payloadSlots(GfxRenderer& renderer) {
  const auto& ops = XP_DEFINITION_STORAGE;
  const std::string first = "first\nsecond\n\n";
  const std::string source = first + std::string(99, 'x');
  for (auto kind : {Kind::Bytes, Kind::Copy, Kind::Move}) {
    for (uint8_t index : {0, 1}) {
      XpDefinitionPayloadStorage storage{};
      construct(storage, kind, "Parent", source, false);
      auto& owner = DefinitionPayload::get(&storage);
      if (index) {
        XpDefinitionPayloadStorage candidate{};
        construct(candidate, kind, "Child", source, false);
        auto& staged = DefinitionPayload::get(&candidate);
        owner.slot(1) = std::move(staged.slot(0));
        std::destroy_at(&staged);
      }
      auto& slot = owner.slot(index);
      assert(ops.pages(&storage, index) == &slot.pages);
      assert(viewOf(ops.text(&storage, index)) == source);
      const size_t bytes = (first.size() / 32 + 8) * sizeof(DefinitionPayload::Line);
      // Truncation precedes admission. Refuse each independent limit by one byte.
      HalMemory::available = 8192 + bytes - 1;
      assert(!ops.begin(&storage, index, first.size()).data);
      assert(slot.textView() == first && slot.lines.empty());
      ++HalMemory::available;
      HalMemory::largest = bytes - 1;
      assert(!ops.begin(&storage, index, first.size()).data);
      HalMemory::largest = bytes;
      assert(viewOf(ops.begin(&storage, index, first.size())) == first);
      const size_t capacity = slot.lines.capacity();
      for (size_t i = 0; i < capacity; ++i) assert(ops.append(&storage, index, 0, 1, false));
      const size_t growth = 2 * capacity * sizeof(DefinitionPayload::Line);
      HalMemory::available = 8192 + growth;
      HalMemory::largest = growth - 1;
      assert(!ops.append(&storage, index, 0, 1, false));
      ++HalMemory::largest;
      --HalMemory::available;
      assert(!ops.append(&storage, index, 0, 1, false));
      ++HalMemory::available;
      assert(slot.lines.size() == capacity && ops.append(&storage, index, 0, 1, false));
      assert(ops.finish(&storage, index, 0) == 0 && slot.lines.empty());
      HalMemory::available = 1024 * 1024;
      HalMemory::largest = SIZE_MAX;
      assert(ops.append(&storage, index, 0, 5, true));
      assert(ops.append(&storage, index, 6, 6, false));
      assert(ops.append(&storage, index, 13, 0, false));
      assert(ops.finish(&storage, index, 1) == 2 && slot.lines.size() == 2);
      if (index) {
        assert(owner.slot(0).textView() == source && viewOf(headword(&storage)) == "Parent");
        payload_release(&storage, 0, 1);
        assert(viewOf(headword(&storage)) == "Parent");
        payload_commit(&storage);
      }
      assert(viewOf(headword(&storage)) == (index ? "Child" : "Parent"));
      assert(owner.slot(0).textView() == first);
      assert(std::holds_alternative<DictionaryBuffer>(owner.slot(0).text) == (kind == Kind::Bytes));
      compareRows(owner, renderer, 0);
      compareRows(owner, renderer, 1);
      assert(selectPages(owner, renderer, 0));
      payload_release(&storage, 0, 0);
      assert(owner.slot(0).headword.empty() && owner.slot(0).textView().empty() && owner.slot(0).lines.empty());
      std::destroy_at(&owner);
    }
    // Keep the styled pages alive when the backing text is released.
    XpDefinitionPayloadStorage storage{};
    construct(storage, kind, "Styled", "<p>Public</p>", true);
    auto& owner = DefinitionPayload::get(&storage);
    styledAvailable = true;
    assert(prepare(owner, renderer, true, {0, 0, 90, 25}));
    auto& pages = owner.slot(0).pages;
    assert(pages.size() == 4);
    for (int i = 0; i < 4; ++i) pages[i]->tag = 20 + i;
    owner.selectionPages.push_back(std::make_unique<Page>());
    for (int pass = 0; pass < 2; ++pass) {
      payload_clear_text(&storage, 0);
      for (int page : {3, 0, 2, 1}) {
        const auto read = page_bytes(&storage, page);
        assert(read.len == 1 && read.data[0] == 20 + page);
      }
      assert(!page_bytes(&storage, 4).len && !page_bytes(&storage, -1).len);
      assert(viewOf(headword(&storage)) == "Styled");
    }
    payload_release(&storage, 0, 1);
    const auto fallback = page_bytes(&storage, 0);
    assert(fallback.len == 1 && fallback.data[0] == 0);
    styledAvailable = false;
    std::destroy_at(&owner);
  }
}
