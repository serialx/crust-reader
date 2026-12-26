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
