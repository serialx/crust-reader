// Frozen host record conversion from J5B.
void assign(std::string& target, XpKoPath path) {
  target = copy(path.text);
  if (path.inner) target.erase(path.inner, 3);
  if (path.outer) target.erase(5, 3);
}
extern "C" {
XpSyncSpan xp_ko_document(void* raw) { return syncSpan(*static_cast<const std::string*>(raw)); }
void xp_ko_input(const void* record, XpKoInput* out) {
  const auto& p = *static_cast<const KOReaderProgress*>(record);
  *out = {};
  out->document = syncSpan(p.document);
  out->progress = syncSpan(p.progress);
  out->percentage = p.percentage;
  if (p.metadata) {
    auto& m = *p.metadata;
    out->has_metadata = true;
    out->metadata = {syncSpan(m.filename),  syncSpan(m.title),         syncSpan(m.authors),
                     syncSpan(m.extraJson), syncSpan(m.isbn),          syncSpan(m.asin),
                     syncSpan(m.series),    m.seriesIndex.value_or(0), m.seriesIndex.has_value()};
  }
  if (p.position) {
    auto& r = *p.position;
    out->has_position = true;
    out->rich = {
        r.pctQ, r.spineIndex, r.pageNumber, r.totalPages, r.paragraphIndex.value_or(0), r.paragraphIndex.has_value()};
    out->xpath = syncSpan(r.xpath);
  }
}
void xp_ko_receive(void* raw, const XpKoOutput* value) {
  auto& p = *static_cast<KOReaderProgress*>(raw);
  p.document = copy(value->document);
  assign(p.progress, value->progress);
  p.percentage = value->percentage;
  p.device = copy(value->device);
  p.deviceId = copy(value->device_id);
  p.timestamp = value->timestamp;
  if (!value->has_position) {
    p.position.reset();
    return;
  }
  auto& r = p.position.emplace();
  r.pctQ = value->rich.pct;
  r.spineIndex = value->rich.spine;
  r.pageNumber = value->rich.page;
  r.totalPages = value->rich.pages;
  if (value->rich.has_paragraph) r.paragraphIndex = value->rich.paragraph;
  assign(r.xpath, value->xpath);
}
}
