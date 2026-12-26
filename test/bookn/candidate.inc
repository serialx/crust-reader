GfxRenderer renderer;
extern "C" {
void* test_open();
void test_close(void*);
void test_load(void*, XpAppText, XpAppText);
uint8_t test_active(void*);
void test_view(void*, uint8_t, XpEpubEndView*);
void test_action(void*);
static XpUiInput snapshot;
void test_snapshot(XpUiInput* out) { *out = snapshot; }
void test_dispatch(uint32_t action, int selected, XpAppText path) {
  trace("action %d selected %d", int(action), selected);
  if (path.len) Storage.open(reinterpret_cast<const char*>(path.data));
}
void test_reason(uint8_t);
void xp_card_info(const char* a, const char* b) { trace("%s%s", a, b); }
bool xp_book_less(const char* a, const char* b) { return FsHelpers::naturalLess(a, b); }
bool xp_book_show_hidden() { return SETTINGS.showHiddenFiles; }
}
static void reason(unsigned code) { test_reason(code); }
static void exercise(const char* path) {
  auto owned = std::unique_ptr<void, void (*)(void*)>(test_open(), test_close);
  auto end = owned.get();
  if (!end) return trace("owner refused");
  assert(!test_active(end));
  auto text = [](const char* s) -> XpAppText { return {reinterpret_cast<const uint8_t*>(s), strlen(s)}; };
  test_load(end, text(path), text("Home"));
  test_load(end, text(path), text("Changed"));
  XpEpubEndView view{};
  test_view(end, XP_EPUB_END_SNAPSHOT, &view);
  assert(bool(test_active(end)) == (view.count != 0));
  for (unsigned i = 0; i < view.count; ++i) trace("row %.*s", int(view.labels[i].len), view.labels[i].data);
  test_view(end, XP_EPUB_END_KEEP, &view);
  trace("source %.*s", int(view.labels[0].len), view.labels[0].data);
  if (!view.count) return;
  removed = true;
  auto key = [&](XpUiInput input) {
    snapshot = input;
    test_action(end);
  };
  auto commit = [&] {
    test_view(end, XP_EPUB_END_LOCK_VIEW, &view);
    test_view(end, XP_EPUB_END_COMMIT, &view);
  };
  drive(key, commit, [&] { test_view(end, XP_EPUB_END_REJECT, &view); }, view.count);
}
