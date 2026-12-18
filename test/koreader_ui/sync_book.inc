// The effects fixture supplies a deterministic cache. The reader load fixture
// runs the same Rust transaction against real ZIP and book.bin files.
static unsigned attempts, opens, closes;
static bool live;
static void* openBook(XpAppText path, XpAppText cache, XpSyncBookView* out) {
  assert(!live && path.len == 10 && cache.len == 5);
  ++attempts;
  trace("book-load 0 1");
  if (!scenario.load) return nullptr;
  ++opens;
  live = true;
  out->title = {reinterpret_cast<const uint8_t*>("Title"), 5};
  out->author = {reinterpret_cast<const uint8_t*>("Author"), 6};
  return &live;
}
static void closeBook(void* handle) {
  assert(live && handle == &live && opens == closes + 1);
  live = false;
  ++closes;
}
#define xp_sync_book_open openBook
#define xp_sync_book_close closeBook
