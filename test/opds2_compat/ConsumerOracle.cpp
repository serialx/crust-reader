#include <Arduino.h>
#include <Opds2Parser.h>

// The two public APIs take contiguous input. Include the unmodified implementation
// so the same callbacks can also be exercised with split tokens.
#include <OpdsPublicationDoc.cpp>
#include <algorithm>
#include <cctype>
#include <cstdlib>
#include <iostream>
#include <new>

namespace {
struct alignas(std::max_align_t) Allocation {
  size_t bytes;
};
size_t live, peak;
bool measuring;
}  // namespace

// Record requested bytes, excluding the input and the oracle's own output.
void* operator new(size_t n) {
  auto* p = static_cast<Allocation*>(std::malloc(sizeof(Allocation) + n));
  if (!p) throw std::bad_alloc();
  p->bytes = measuring ? n : 0;
  live += p->bytes;
  peak = std::max(peak, live);
  return p + 1;
}
void operator delete(void* ptr) noexcept {
  if (!ptr) return;
  auto* p = static_cast<Allocation*>(ptr) - 1;
  live -= p->bytes;
  std::free(p);
}
void operator delete(void* ptr, size_t) noexcept { ::operator delete(ptr); }

namespace {
void field(const std::string& s) {
  static constexpr char digits[] = "0123456789abcdef";
  for (const unsigned char c : s) std::cout << digits[c >> 4] << digits[c & 15];
  std::cout << '|';
}
void number(long long n) { std::cout << n << '|'; }
void entries(const std::vector<OpdsEntry>& rows) {
  number(rows.size());
  for (const auto& row : rows) {
    number(static_cast<int>(row.type));
    number(row.purchase);
    number(row.indirect);
    number(row.lcpLicense);
    for (const auto* s : {&row.title, &row.author, &row.href, &row.id, &row.heading, &row.detail, &row.selfHref,
                          &row.description, &row.coverHref})
      field(*s);
  }
}
template <typename Sink>
void chunks(const std::string& text, size_t chunk, Sink sink) {
  for (size_t i = 0; i < text.size(); i += chunk) sink(text.data() + i, std::min(chunk, text.size() - i));
}

void feed(const std::string& text, size_t chunk, const char* lang, size_t rows, size_t facets) {
  ESP.rows = rows;
  peak = 0;
  measuring = true;
  Opds2Parser p;
  ESP.rows = facets;
  p.setPreferredLanguage(*lang ? lang : nullptr);
  chunks(text, chunk, [&](const char* b, size_t n) {
    if (chunk == 1)
      p.write(static_cast<uint8_t>(*b));
    else
      p.write(reinterpret_cast<const uint8_t*>(b), n);
  });
  p.flush();
  measuring = false;
  number(peak);
  number(p.error());
  number(p.truncated());
  number(p.truncatedEntryTotal());
  number(p.currentPage());
  number(p.pageCount());
  for (const auto* s :
       {&p.getFeedTitle(), &p.getSearchTemplate(), &p.getNextPageUrl(), &p.getPrevPageUrl(), &p.getFirstPageUrl(),
        &p.getLastPageUrl(), &p.getShelfUrl(), &p.getWishlistUrl(), &p.getHistoryUrl()})
    field(*s);
  entries(p.getEntries());
  entries(p.takeFacetEntries());
}

void publication(const std::string& text, size_t chunk, const char* lang) {
  OpdsPublication doc;
  std::string href;
  bool ok, epub = false;
  if (chunk >= text.size()) {
    parseOpdsPublicationDoc(text.data(), text.size(), doc, *lang ? lang : nullptr);
    ok = resolveOpdsIndirectAcquisition(text.data(), text.size(), href, epub);
  } else {
    PubDoc2Ctx c;
    c.out = &doc;
    for (size_t i = 0; lang[i] && i + 1 < sizeof(c.preferredLang); ++i)
      c.preferredLang[i] = static_cast<char>(std::tolower(static_cast<unsigned char>(lang[i])));
    StreamingJsonParser detail({&c, &pubOnKey, &pubOnString, &pubOnNumber, nullptr, nullptr, &pubOnObjStart,
                                &pubOnObjEnd, &pubOnArrStart, &pubOnArrEnd});
    PubDocCtx r;
    r.outHref = &href;
    r.outIsEpub = &epub;
    StreamingJsonParser resolve(
        {&r, &onKey, &onString, nullptr, nullptr, nullptr, &onObjectStart, &onObjectEnd, &onArrayStart, &onArrayEnd});
    chunks(text, chunk, [&](const char* b, size_t n) {
      detail.feed(b, n);
      resolve.feed(b, n);
    });
    doc.valid = !detail.hasError() && !c.depth && !doc.title.empty();
    const bool complete = !resolve.hasError() && !r.depth && !r.linkObjectDepth && !r.inLinksArray;
    epub = complete && r.bestIsEpub;
    ok = complete && !href.empty();
  }
  const auto& a = doc.availability;
  for (const auto* s : {&doc.title, &doc.author, &doc.description, &doc.language, &doc.publisher, &doc.published,
                        &doc.coverHref, &doc.acquisitionHref, &doc.price, &doc.availability.state})
    field(*s);
  for (int n : {a.copiesTotal, a.copiesAvailable, a.holdsTotal, a.holdsPosition}) number(n);
  for (bool b : {a.present(), doc.indirect, doc.purchase, doc.valid, ok, epub}) number(b);
  field(href);
}
}  // namespace

int main() {
  size_t rows, facets, length;
  std::string lang;
  while (std::cin >> rows >> facets >> lang >> length) {
    if (std::cin.get() != '\n') return 2;
    std::string text(length, '\0');
    if (!std::cin.read(text.data(), length)) return 2;
    if (lang == "-") lang.clear();
    for (size_t chunk : {1, 7, 31, 1024, 2048, 1073741824}) {
      feed(text, chunk, lang.c_str(), rows, facets);
      if (live) return 3;
      publication(text, chunk, lang.c_str());
      std::cout << '\n';
    }
  }
  return std::cin.eof() ? 0 : 2;
}
