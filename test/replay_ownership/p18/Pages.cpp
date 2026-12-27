// The white page and DetachedRows are the shipping text. The panel and the heap limits are doubles.
#include <Memory.h>
#include <PresentationSource.h>
#undef NDEBUG
#include <cassert>
#include <cstddef>
#include <cstdio>
#include <cstdlib>
#include <mutex>
#include <optional>
#include <thread>
#include <vector>

struct XpFrozenEpubPage {
  uint32_t references;
  uint8_t page, orientation;
};
struct Reader {
  uint8_t page = 7, orientation = 1;
  bool readable = true, lost = false, operands = true;
  uint32_t freezes = 0, reopens = 0;
};
static_assert(sizeof(Reader) == 16);

// The layout of Registry in app/epub/render/pages.rs, for the assertions below.
struct ReaderPageRegistry {
  struct Images {
    void* reader;
    uint32_t* values;
    uint32_t count;
    uint32_t layout;
    uint8_t committedPeer[32];
  } images;
  void* first;
  XpFrozenEpubPage* sleep;
  bool sleeping;
  static ReaderPageRegistry* current();
};
struct ResidentImageFrame {
  static bool replayWhite(void*, PresentationSource::Use, void*, DetachedRows*, bool);
};

// One section stands for the interrupt mask that all page operations share on the device.
std::mutex section;
extern "C" void test_lock() { section.lock(); }
extern "C" void test_unlock() { section.unlock(); }
using portMUX_TYPE = int;
#define portMUX_INITIALIZER_UNLOCKED 0
#define portENTER_CRITICAL(m) ((void)(m), test_lock())
#define portEXIT_CRITICAL(m) ((void)(m), test_unlock())

std::atomic<int> live = 0;
int limit = -1;
bool logging = false;
std::vector<size_t> sizes;
extern "C" bool test_allocate(size_t bytes) {
  if (limit == 0) return false;
  if (limit > 0) --limit;
  if (logging) sizes.push_back(bytes);
  ++live;
  return true;
}
extern "C" void test_free(size_t) { --live; }
extern "C" uint8_t test_file = 1, test_orientation = 0;
int published = 0, forgotten = 0;
extern "C" void xp_native_replay_publish(void* owner, PresentationSource::Replay replay) {
  assert(owner && replay);
  ++published;
}
extern "C" void xp_native_source_forget(const void* owner) {
  assert(owner);
  ++forgotten;
}

extern "C" {
uint32_t test_releases();
void xp_epub_sleep_begin();
void xp_epub_sleep_end();
ReaderPageRegistry* test_registry();
void xp_epub_release_page(XpFrozenEpubPage*);
bool xp_epub_page_replay(void*, PresentationSource::Use, void*, DetachedRows*, bool);
bool test_ensure(Reader&);
void test_publish(Reader&);
void test_close(Reader&);
XpFrozenEpubPage* test_borrow(const Reader*);
XpFrozenEpubPage* test_shown(const Reader&);
void* test_open(const Reader&, XpFrozenEpubPage*);
void test_leave(void*);
// The page of the pending toolbar on the panel, or null.
extern XpFrozenEpubPage* test_pending;
void test_fingerprints(uint32_t layout, uint32_t count);
}
#include "native.inc"
ReaderPageRegistry* ReaderPageRegistry::current() { return test_registry(); }

ReaderPageRegistry& registry() { return *ReaderPageRegistry::current(); }

void expect(const uint8_t* rows, uint8_t page, int first, int count) {
  assert(rows);
  for (int y = 0; y < count; ++y)
    for (int x = 0; x < 99; ++x) assert(rows[y * 99 + x] == uint8_t(page ^ uint8_t(first + y)));
}
void expect(const DetachedRows& rows, uint8_t page) {
  expect(rows.band(0, 80), page, 0, 80);
  expect(rows.band(480, 48), page, 480, 48);
}
struct Open {
  Reader reader;
  Open() {
    assert(test_ensure(reader));
    test_publish(reader);
  }
  void close() { test_close(reader); }
};
bool detach(Reader& reader, DetachedRows& rows, bool repeat) {
  return xp_epub_page_replay(&reader, nullptr, nullptr, &rows, repeat);
}

void lifetime() {
  Reader first, second;
  limit = 0;
  assert(!test_ensure(first) && !ReaderPageRegistry::current());
  limit = -1;
  assert(test_ensure(first) && test_ensure(first) && live == 1 && !test_ensure(second));
  auto* images = reinterpret_cast<ReaderPageRegistry::Images*>(ReaderPageRegistry::current());
  assert(images->reader == &first && !images->values && !images->count && !images->layout);
  for (auto b : images->committedPeer) assert(!b);
  assert(!registry().first && !registry().sleep && !registry().sleeping);
  // Another reader neither borrows nor closes this one.
  test_close(second);
  assert(live == 1 && !test_borrow(&first) && !test_borrow(nullptr));
  test_publish(first);
  assert(published == 1);
  test_close(first);
  assert(!live && !ReaderPageRegistry::current() && forgotten == 2);
}

void visit() {
  Open open;
  auto& reader = open.reader;
  struct Seen {
    Reader& reader;
    int calls = 0;
  } seen{reader};
  auto use = [](void* p, PresentationRows& rows) {
    auto& seen = *static_cast<Seen*>(p);
    std::vector<uint8_t> strip(80 * 99);
    assert(rows.paintRows(strip.data(), 160, 80) && !rows.popup && !rows.redrawScratch);
    expect(strip.data(), 7, 160, 80);
    // A nested consumer shares the open page and keeps it longer than the visitor.
    DetachedRows nested;
    assert(detach(seen.reader, nested, false) && seen.reader.freezes == 1);
    expect(nested, 7);
    auto* page = test_borrow(&seen.reader);
    assert(page == rows.owner && page->references == 3);
    xp_epub_release_page(page);
    ++seen.calls;
  };
  assert(xp_epub_page_replay(&reader, use, &seen, nullptr, false) && seen.calls == 1);
  assert(live == 1 && !registry().first);
  reader.readable = false;
  assert(!xp_epub_page_replay(&reader, use, &seen, nullptr, false) && seen.calls == 1);
  open.close();
}

void once() {
  Open open;
  sizes.clear();
  logging = true;
  DetachedRows rows;
  assert(detach(open.reader, rows, false));
  logging = false;
  // Page, owner, then strip.
  assert(sizes.size() == 3 && sizes[2] == 80 * 99 && live == 4);
  assert(!rows.canReleasePixels() && !rows.allBandsPrepared() && !rows.redrawScratch() && !rows.planBytes());
  assert(rows.prepare());
  open.close();
  assert(!ReaderPageRegistry::current() && live == 3);
  expect(rows, 7);
  rows.reset();
  assert(!live);
}

void shared() {
  Open open;
  auto& reader = open.reader;
  DetachedRows first, second;
  assert(detach(reader, first, false) && detach(reader, second, true) && reader.freezes == 1);
  assert(second.canReleasePixels());
  auto* page = test_borrow(nullptr);
  assert(page && page->references == 3);
  assert(second.releasePixels() && live == 5);
  limit = 0;
  assert(!second.prepare() && !second && page->references == 2);
  limit = -1;
  assert(detach(reader, second, true) && second.releasePixels() && second.prepare());
  first.reset();
  expect(second, 7);
  // A new page forgets the old one, which stays readable for its last holder.
  reader.page = 9;
  test_publish(reader);
  assert(!test_borrow(&reader));
  assert(detach(reader, first, false) && reader.freezes == 2);
  expect(first, 9);
  expect(second, 7);
  second.reset();
  assert(page->references == 1);
  xp_epub_release_page(page);
  open.close();
  first.reset();
  assert(!live);

  // Two illustrations need the open book, so the page stays loaded between reads.
  Open book;
  uint32_t values[2]{};
  registry().images.values = values;
  registry().images.count = 2;
  assert(detach(book.reader, first, true) && first.releasePixels() && live == 3 && first.prepare());
  assert(!book.reader.reopens);
  registry().images.count = 1;
  registry().images.values = nullptr;
  first.reset();
  book.close();
}

void mono() {
  // Fail every reservation in order, then fail the paint, then read twice.
  for (int n = 0; n <= 11; ++n) {
    Open open;
    DetachedRows rows;
    rows.forSleep = true;
    xp_epub_sleep_begin();
    if (n == 10) open.reader.page = 0;
    sizes.clear();
    logging = true;
    limit = n < 10 ? n : -1;
    const bool ok = detach(open.reader, rows, true);
    limit = -1;
    logging = false;
    xp_epub_sleep_end();
    open.close();
    assert(ok == (n == 11));
    if (!ok) {
      assert(!rows && !live);
      continue;
    }
    assert(sizes.size() == 10);
    for (int i = 1; i <= 6; ++i) assert(sizes[i] == 7920);
    assert(sizes[7] == 4752);
    assert(live == 9);
    limit = 0;
    for (int pass = 0; pass < 2; ++pass) {
      assert(rows.prepare());
      for (int y = 0; y < 528; y += 80) {
        const int count = y == 480 ? 48 : 80;
        expect(rows.band(y, count), 7, y, count);
      }
      expect(rows.band(12, 32), 7, 12, 32);
      assert(!rows.band(527, 2));
      assert(rows.releasePixels());
    }
    assert(!open.reader.reopens && live == 1);
    rows.reset();
    limit = -1;
    assert(!live);
  }
}

void repeated() {
  Open open;
  auto& reader = open.reader;
  DetachedRows rows;
  sizes.clear();
  logging = true;
  assert(detach(reader, rows, true));
  logging = false;
  assert(sizes.size() == 5 && sizes[2] == 80 * 99 && live == 6);
  open.close();
  assert(rows.prepare() && !reader.reopens);
  expect(rows, 7);
  assert(rows.releasePixels() && live == 2);
  test_orientation = 0;
  assert(rows.prepare() && reader.reopens == 1 && test_orientation == 1);
  expect(rows, 7);
  // Each failed allocation of a reopen keeps no partial page.
  for (int n = 0; n < 3; ++n) {
    DetachedRows retry;
    Open next;
    assert(detach(next.reader, retry, true) && retry.releasePixels());
    limit = n;
    assert(!retry.prepare() && !retry);
    limit = -1;
    next.close();
    assert(live == 5);
  }
  // A changed book refuses the old operands.
  assert(rows.releasePixels());
  ++test_file;
  assert(!rows.prepare() && !rows && !live);
}

// Several illustrations cost four bytes each. The reader keeps them while it is idle.
void fingerprints() {
  test_fingerprints(5, 3);  // Without a reader there is nothing to describe.
  assert(!live);
  Open open;
  auto& images = registry().images;
  sizes.clear();
  logging = true;
  test_fingerprints(5, 3);
  logging = false;
  assert(sizes == std::vector<size_t>{12} && live == 2 && images.layout == 5 && images.count == 3);
  for (uint32_t i = 0; i < 3; ++i) assert(images.values[i] == (5 ^ i));
  auto* kept = images.values;
  DetachedRows rows;
  assert(detach(open.reader, rows, true) && rows.releasePixels());
  rows.reset();
  test_publish(open.reader);
  assert(images.values == kept && live == 2);
  test_fingerprints(6, 2);
  assert(images.count == 2 && images.layout == 6 && live == 2);
  test_fingerprints(0, 0);
  assert(!images.values && !images.count && live == 1);
  open.close();
}

void failures() {
  for (bool repeat : {false, true}) {
    for (int n = 0; n < (repeat ? 5 : 3); ++n) {
      Open open;
      DetachedRows rows;
      limit = n;
      const bool ok = detach(open.reader, rows, repeat);
      limit = -1;
      // Without operands the consumer still gets one read of the page.
      assert(ok == (n >= 3) && bool(rows) == ok && !(rows && rows.canReleasePixels()));
      if (ok) expect(rows, 7);
      rows.reset();
      assert(live == 1 && !registry().first);
      open.close();
    }
  }
  Open open;
  open.reader.operands = false;
  DetachedRows rows;
  assert(detach(open.reader, rows, true) && !rows.canReleasePixels() && live == 4);
  expect(rows, 7);
  rows.reset();
  open.reader.readable = false;
  assert(!detach(open.reader, rows, true) && !rows && live == 1);
  open.close();
}

void lostPartial() {
  Open open;
  open.reader.lost = true;
  const auto before = test_releases();
  int calls = 0;
  auto use = [](void* p, PresentationRows& rows) {
    std::vector<uint8_t> strip(80 * 99);
    assert(rows.paintRows(strip.data(), 0, 80));
    for (auto b : strip) assert(b == 255);
    ++*static_cast<int*>(p);
  };
  assert(xp_epub_page_replay(&open.reader, use, &calls, nullptr, false) && calls == 1);
  DetachedRows rows;
  assert(detach(open.reader, rows, true) && rows.prepare() && rows.band(0, 80)[80 * 99 - 1] == 255);
  assert(test_releases() == before);
  rows.reset();
  xp_epub_sleep_begin();
  assert(detach(open.reader, rows, true) && rows.prepare() && rows.band(0, 80)[80 * 99 - 1] == 255);
  assert(test_releases() == before + 1);
  xp_epub_sleep_end();
  // The direct toolbar refuses this page because nothing is shown.
  assert(!test_shown(open.reader));
  open.close();
}

void sleep() {
  Open open;
  auto& reader = open.reader;
  DetachedRows rows;
  registry().sleeping = true;
  const auto before = test_releases();
  assert(detach(reader, rows, false));
  auto* page = registry().sleep;
  assert(page && page->references == 2 && test_shown(reader) == page);
  rows.reset();
  assert(page->references == 1 && detach(reader, rows, true) && reader.freezes == 1 && registry().sleep == page);
  assert(test_releases() == before);  // Neither a single pass nor a shared page evicts the cache.
  // Publishing a page keeps the page held for sleep, as before.
  test_publish(reader);
  assert(test_borrow(&reader) == page);
  xp_epub_release_page(page);
  // The sleep screen gives the page up while the rows still show it. A second end does nothing.
  assert(page->references == 2);
  xp_epub_sleep_end();
  assert(!registry().sleeping && !registry().sleep && page->references == 1);
  xp_epub_sleep_end();
  assert(page->references == 1 && test_borrow(&reader) == nullptr);
  expect(rows, 7);
  rows.reset();
  assert(live == 1);
  // The pending toolbar retains its page before any consumer. Exit drops an untaken reference.
  assert(detach(reader, rows, false));
  test_pending = test_shown(reader);
  xp_epub_sleep_begin();
  assert(registry().sleeping && registry().sleep == test_pending && test_pending->references == 2);
  test_pending = nullptr;
  xp_epub_sleep_begin();
  assert(registry().sleep && registry().sleep->references == 2);
  open.close();
  assert(live == 3);
  rows.reset();
  assert(!live);
  // The screen closed the reader first. Both ends of the sleep then have nothing to keep.
  xp_epub_sleep_begin();
  xp_epub_sleep_end();
  assert(!live);
}

// Every illustration of a page that several consumers share outlives all of them but not the reader.
void sharedImages() {
  Open open;
  auto& reader = open.reader;
  test_fingerprints(11, 3);
  DetachedRows menu, sleepRows;
  assert(detach(reader, menu, true));
  xp_epub_sleep_begin();
  // Several illustrations need the open book, so no consumer reopens the page itself.
  assert(detach(reader, sleepRows, true) && reader.freezes == 1);
  auto* page = test_shown(reader);
  assert(page->references == 3 && registry().images.count == 3);
  menu.reset();
  assert(sleepRows.releasePixels() && sleepRows.prepare() && !reader.reopens);
  expect(sleepRows, 7);
  xp_epub_sleep_end();
  assert(page->references == 1);
  sleepRows.reset();
  test_fingerprints(11, 0);
  open.close();
}

void toolbarNode() {
  Open open;
  auto& reader = open.reader;
  DetachedRows before, after;
  assert(detach(reader, before, false));
  auto* page = test_borrow(&reader);
  // A loan names its reader or takes any open page. Another reader gets nothing.
  Reader other;
  assert(!test_borrow(&other) && !test_shown(other) && test_borrow(nullptr) == page);
  xp_epub_release_page(page);
  {
    // A pending toolbar shares the page of detached rows. Drop them out of order.
    void* node = test_open(reader, page);
    reader.page = 8;
    assert(detach(reader, after, true) && reader.freezes == 1);
    before.reset();
    test_leave(node);
    expect(after, 7);
    node = test_open(reader, page);
    after.reset();
    assert(test_borrow(nullptr) == page);
    xp_epub_release_page(page);
    test_publish(reader);
    assert(!test_borrow(nullptr));
    test_leave(node);
  }
  xp_epub_release_page(page);
  open.close();
}

// A serial screenshot releases its rows without the render lock while a page turn or an exit forgets them.
void race() {
  for (int round = 0; round < 4000; ++round) {
    Open open;
    DetachedRows shot, other;
    if (round & 2) xp_epub_sleep_begin();
    assert(detach(open.reader, shot, false) && detach(open.reader, other, true));
    std::atomic<int> ready = 0;
    auto start = [&] {
      ++ready;
      while (ready < 3) std::this_thread::yield();
    };
    std::thread serial([&] {
      start();
      shot.reset();
    });
    std::thread second([&] {
      start();
      other.reset();
    });
    start();
    if (round & 1) test_publish(open.reader);
    if (round & 4) xp_epub_sleep_end();
    open.close();
    serial.join();
    second.join();
    assert(!live && !ReaderPageRegistry::current());
  }
}

int main() {
  for (auto test : {lifetime, visit, once, shared, repeated, fingerprints, failures, lostPartial, sleep, sharedImages,
                    toolbarNode, mono, race}) {
    test();
    assert(!live && !ReaderPageRegistry::current());
  }
  puts("EPUB page replay: 13 groups passed");
}
