#include <BookKey.h>
#include <HalStorage.h>
#include <xp_plugin.h>
#include <xp_ui_reader.h>

#include "clipping_store/WebMove.h"
#include "clipping_store/reader_fixture.h"
#include "clipping_store/reader_storage.h"
#include "owner_tables.h"
#include "reader_lifecycle/read_folder_session_fixture.h"

extern "C" uint32_t xp_epub_test_bookmark_offset(XpAppText);
extern "C" uint8_t xp_epub_test_cache_path(void*, XpAppText, XpAppTextSink, void*);

namespace {
using Adapter = clipping_fixture::StorageAdapter;
using Volume = decltype(fake::files);
using Pair = std::pair<std::string, std::string>;
const std::string source = "/books/book.epub";
std::string target, current;
std::vector<Volume> snapshots;
std::vector<Pair> operations;
void* reader;
unsigned updates;

XpAppText wire(const std::string& value) { return {reinterpret_cast<const uint8_t*>(value.data()), value.size()}; }
std::string hash(const std::string& name) { return std::to_string(std::hash<std::string>{}(name)); }
std::string cache(const std::string& name) {
  return "/.crosspoint/epub_" + hash(name) + "_" + std::to_string(source.size()) + "_1";
}
std::string clippingPath(const std::string& name) { return "/.crosspoint/clippings/epub_" + hash(name) + ".bin"; }
std::vector<std::string> paths(const std::string& name) {
  const auto clip = clippingPath(name);
  std::string stem = name.substr(1, name.size() - 6);
  std::replace(stem.begin(), stem.end(), '/', '_');
  const auto bookmark = "/.crosspoint/bookmarks/" + stem + ".json";
  return {bookmark, bookmark + ".bak", bookmark + ".tmp", name + ".key",     name + ".rights",      name + ".meta.json",
          clip,     clip + ".bak",     clip + ".tmp",     clip + ".deleted", clip + ".migrate.bak", cache(name),
          name};
}
enum class Route { Local, Finished, Web, Rename, Dav };
bool moveBook(Route route) {
  switch (route) {
    case Route::Local:
      return xp_clippings_p17_p18_move_book(wire(source), wire(target));
    case Route::Finished:
      assert(xp_epub_test_read_folder_move(reader, wire(source), wire(target), wire(cache(source))));
      return current == target;
    case Route::Web:
    case Route::Rename:
    case Route::Dav: {
      WebMove request{source, target};
      const bool ok = route == Route::Dav ? request.dav() : request.http(route == Route::Rename);
      if (!ok) {
        const bool occupied = fake::files.count(target);
        assert(request.status == (occupied ? (route == Route::Dav ? 412 : 409) : 500));
      }
      return ok;
    }
  }
  std::abort();
}
void run(Route route, const std::string& destination) {
  target = destination;
  const auto old = paths(source), next = paths(target);
  fake::reset();
  uint8_t key[32]{1, 2, 3};
  booktest::files.clear();
  assert(bookkey::write(source, key, sizeof(key), 12345));
  assert(xp_clippings_p18_load(wire(source), wire("Title"), wire("Author"), wire("epub")));
  XpClippingRecord row{};
  row.page_count = 1;
  row.end_offset = 3;
  const std::string note = "annotation";
  assert(xp_epub_test_clipping_insert(reader, &row, wire("Chapter"), {wire(note), &note}) == 0);
  xp_clippings_p18_unload();
  for (const auto& name : old)
    if (!fake::files.count(name)) fake::add(name, name);
  fake::add(old.front(), R"({"bookmarks":[{"name":"saved","si":1,"pp":2,"pc":4,"vo":627}]})");
  const std::string metadata = R"({"serviceBookId":"42"})";
  fake::add(source + ".meta.json", metadata);
  fake::files.at(source + ".key")->bytes = booktest::files.at(source + ".key");
  fake::files.at(cache(source))->directory = true;
  fake::add(cache(source) + "/progress.bin", "");
  auto& progress = fake::files.at(cache(source) + "/progress.bin")->bytes;
  progress.resize(10);
  assert(xp_ui_reader_progress_encode(1, 2, 4, 1, 627, progress.data()) == 10);
  fake::add(cache(source) + "/sections/1", "page");
  if (route == Route::Web || route == Route::Dav) {
    const auto folder = target.substr(0, target.rfind('/'));
    if (!fake::files.count(folder)) {
      fake::add(folder);
      fake::files.at(folder)->directory = true;
    }
  }
  const auto before = fake::files;
  auto restore = [&](const Volume& files) {
    fake::files = files;
    current = source;
    updates = 0;
    snapshots.clear();
    operations.clear();
    fake::failRename = -1;
  };
  restore(before);
  assert(moveBook(route) && current == target && updates == 1 && operations.size() == old.size());
  for (size_t i = 0; i < old.size(); ++i) {
    assert(operations[i] == Pair(old[i], next[i]));
    assert(!fake::files.count(old[i]) && fake::files.at(next[i]) == before.at(old[i]));
  }
  for (const auto suffix : {"/progress.bin", "/sections/1"})
    assert(fake::files.at(cache(target) + suffix) == before.at(cache(source) + suffix));
  booktest::files.clear();
  booktest::files[target + ".key"] = fake::files.at(target + ".key")->bytes;
  uint8_t actual[32]{};
  int64_t expiry = 0;
  assert(bookkey::read(target, actual, &expiry) == sizeof(key) && expiry == 12345 &&
         std::memcmp(key, actual, sizeof(key)) == 0);
  const auto cuts = snapshots;
  const auto& bookmark = fake::files.at(next.front())->bytes;
  assert(xp_epub_test_bookmark_offset({bookmark.data(), bookmark.size()}) == 627);
  auto meta = fake::files.at(target + ".meta.json")->bytes;
  assert(std::string(meta.begin(), meta.end()) == metadata);
  assert(xp_plugin_sidecar_document(meta.data(), meta.size()));
  const auto& bytes = fake::files.at(cache(target) + "/progress.bin")->bytes;
  XpUiReaderProgress decoded{};
  assert(xp_ui_reader_progress_decode(bytes.data(), bytes.size(), &decoded) == 1);
  assert(decoded.page == 2 && decoded.spine == 1 && decoded.has_offset && decoded.offset == 627);
  assert(xp_clippings_p18_load(wire(target), wire("Title"), wire("Author"), wire("epub")));
  uint8_t output[32]{};
  uint32_t length = 0;
  assert(xp_clippings_p18_count() == 1 && xp_clippings_p18_read_text(0, output, sizeof(output), &length));
  assert(std::string(reinterpret_cast<const char*>(output), length) == note);
  xp_clippings_p18_unload();
  for (size_t i = 0; i < old.size(); ++i) {
    restore(before);
    fake::failRename = int(i);
    assert(!moveBook(route) && updates == 0 && current == source && fake::files == before);
    assert(operations.size() == 2 * i + 1);
    for (size_t j = 0; j < i; ++j) assert(operations[i + 1 + j] == Pair(next[i - 1 - j], old[i - 1 - j]));
    restore(before);
    fake::add(next[i], "occupied");
    const auto occupied = fake::files;
    assert(!moveBook(route) && operations.empty() && updates == 0 && fake::files == occupied);
    if (i + 1 == old.size()) break;
    // Restore only the card contents at the cut. The transaction has no persistent journal.
    restore(cuts[i]);
    for (size_t j = 0; j < old.size(); ++j) {
      const auto& path = j <= i ? next[j] : old[j];
      assert(fake::files.at(path) == before.at(old[j]));
      assert(!fake::files.count(j <= i ? old[j] : next[j]));
    }
    assert(fake::files.at(cache(i >= old.size() - 2 ? target : source) + "/progress.bin") ==
           before.at(cache(source) + "/progress.bin"));
    assert(!moveBook(route) && operations.empty() && updates == 0 && fake::files == cuts[i]);
  }
}
std::string lookup() {
  std::string result;
  assert(xp_epub_test_cache_path(
      reader, wire(source),
      [](void* ctx, XpAppText path) -> uint8_t {
        *static_cast<std::string*>(ctx) = Adapter::text(path);
        return 1;
      },
      &result));
  return result;
}

void networkEdges() {
  for (bool dav : {false, true}) {
    fake::reset();
    target = "/books/new.epub";
    current = source;
    fake::add(source, source);
    WebMove plain{source, target};
    if (!dav) plain.argument = std::string("new.epub\0suffix", 15);
    assert(dav ? plain.dav() : plain.http(true));
    assert(fake::files.count(target) && !fake::files.count(source));
    const auto clip = clippingPath(target);
    fake::add(clip, "folder annotation");
    const auto before = fake::files;
    WebMove folder{"/books", "/new"};
    if (dav) {
      WebMove failed{"/books", "/new"};
      fake::failRename = 1;
      assert(!failed.dav() && failed.status == 500 && fake::failureTriggered && fake::files == before);
      assert(folder.dav() && fake::files.count("/new/new.epub"));
      assert(!fake::files.count(clip) && fake::files.at(clippingPath("/new/new.epub")) == before.at(clip));
    } else {
      assert(!folder.http(true) && folder.status == 400 && fake::files == before);
    }
  }
  for (bool fail : {false, true}) {
    fake::reset();
    current = source;
    updates = 0;
    fake::add(source, source);
    fake::add(source + ".key");
    fake::add(target, "old");
    fake::failRename = fail ? 1 : -1;
    WebMove replace{source, target};
    replace.overwrite = true;
    assert(replace.dav() == !fail);
    assert(replace.status == (fail ? 500 : 204) && updates == unsigned(!fail));
    assert(!fake::files.count(fail ? target : source));
    assert(fake::files.count((fail ? source : target) + ".key"));
  }
}

enum class Upgrade { Reader, Missing, Collision, Failure, Local, LocalFailure, LocalCollision };
void upgrade(Upgrade mode) {
  fake::reset();
  target = mode == Upgrade::Reader ? "/read/book.epub" : "/books/new.epub";
  current = source;
  operations.clear();
  snapshots.clear();
  updates = 0;
  const auto legacy = "/.crosspoint/epub_" + hash(source);
  fake::add(legacy + "/progress.bin", "");
  fake::add(legacy + "/sections/1", "stale");
  auto saved = fake::files.at(legacy + "/progress.bin");
  saved->bytes.resize(10);
  assert(xp_ui_reader_progress_encode(1, 2, 4, 1, 627, saved->bytes.data()) == 10);
  const auto verifyPosition = [&saved] {
    XpUiReaderProgress decoded{};
    assert(xp_ui_reader_progress_decode(saved->bytes.data(), saved->bytes.size(), &decoded) == 1);
    assert(decoded.spine == 1 && decoded.page == 2 && decoded.has_offset && decoded.offset == 627);
  };
  if (mode != Upgrade::Missing) fake::add(source, source);
  if (mode == Upgrade::Collision) fake::add(cache(source) + "/progress.bin", "other");
  if (mode == Upgrade::Failure || mode == Upgrade::LocalFailure) fake::failRename = 0;
  if (mode == Upgrade::LocalCollision) {
    fake::add(cache(target) + "/progress.bin", "other");
    const auto before = fake::files;
    assert(!moveBook(Route::Local) && operations.empty() && fake::files == before);
    verifyPosition();
    return;
  }
  if (mode == Upgrade::Local || mode == Upgrade::LocalFailure) {
    bool moved = moveBook(Route::Local);
    assert(moved == (mode == Upgrade::Local));
    assert(fake::files.at((moved ? cache(target) : legacy) + "/progress.bin") == saved);
    assert(!fake::files.count(cache(target) + "/sections"));
    verifyPosition();
    return;
  }
  const auto selected = lookup();
  if (mode == Upgrade::Reader) {
    assert(selected == cache(source) && !fake::files.count(legacy) && !fake::files.count(selected + "/sections"));
    assert(fake::files.at(selected + "/progress.bin") == saved);
    assert(moveBook(Route::Finished) && fake::files.at(cache(target) + "/progress.bin") == saved);
  } else {
    assert(fake::files.at(legacy + "/progress.bin") == saved);
    if (mode == Upgrade::Collision) {
      assert(selected == cache(source) && fake::files.at(selected + "/progress.bin") != saved);
    } else
      assert(selected == legacy);
  }
  verifyPosition();
}
}  // namespace

int main() {
  auto leaves = retirement_fixture::leavesDefaults();
  auto resources = retirement_fixture::resourcesDefaults();
  auto runtime = retirement_fixture::modelRuntime();
  runtime.render_lock = []() -> void* { return reinterpret_cast<void*>(1); };
  runtime.render_unlock = [](void*) {};
  Adapter storage(leaves, resources);
  storage.quietLog = true;
  leaves.log_enabled = [](uint8_t) -> uint8_t { return 0; };
  resources.path_exists = [](XpAppText path) -> uint8_t {
    return ClippingTestStorage::getInstance().exists(Adapter::text(path).c_str());
  };
  leaves.path_remove_tree = [](XpAppText path) -> uint8_t {
    const auto prefix = Adapter::text(path);
    assert(prefix.ends_with("/sections"));
    std::erase_if(fake::files,
                  [&](const auto& entry) { return entry.first == prefix || entry.first.starts_with(prefix + "/"); });
    return 1;
  };
  leaves.path_rename = [](XpAppText from, XpAppText to) -> uint8_t {
    operations.emplace_back(Adapter::text(from), Adapter::text(to));
    const bool ok = ClippingTestStorage::getInstance().rename(Adapter::text(from).c_str(), Adapter::text(to).c_str());
    snapshots.push_back(fake::files);
    return ok;
  };
  leaves.recents_update_path = [](XpAppText from, XpAppText to, XpAppText old, XpAppText next) {
    assert(Adapter::text(from) == source && Adapter::text(to) == target);
    if (fake::files.count(cache(target))) {
      assert(Adapter::text(old) == cache(source) || Adapter::text(old) == "/.crosspoint/epub_" + hash(source));
      assert(Adapter::text(next) == cache(target));
    } else {
      assert(old.len == 0 && next.len == 0);
    }
    assert(fake::files.count(target) && !fake::files.count(source));
    ++updates;
  };
  leaves.state_open_path = []() { return wire(current); };
  leaves.state_set_open_path = [](XpAppText path) { current = Adapter::text(path); };
  leaves.state_save = []() { assert(current == target); };
  XpAppLegacy legacy{};
  XpAppPlatform platform{&legacy, &resources, &runtime, &leaves};
  XpAppCompatibility compatibility{};
  assert(xp_app_init(&platform, &compatibility) == XP_APP_OK);
  reader = xp_epub_test_read_folder_create(&leaves, &runtime, &resources);
  assert(reader);
  run(Route::Local, "/books/new.epub");
  run(Route::Local, "/books/책-café.epub");
  run(Route::Finished, "/read/book.epub");
  run(Route::Web, "/web/book.epub");
  run(Route::Rename, "/books/책-café.epub");
  run(Route::Dav, "/dav/book.epub");
  run(Route::Dav, "/books/책-café.epub");
  for (const auto route : {Route::Rename, Route::Dav}) {
    run(route, "/books/" + std::string(140, 'a') + ".epub");
  }
  networkEdges();
  for (auto mode : {Upgrade::Reader, Upgrade::Missing, Upgrade::Collision, Upgrade::Failure, Upgrade::Local,
                    Upgrade::LocalFailure, Upgrade::LocalCollision})
    upgrade(mode);
  xp_epub_test_read_folder_destroy(reader);
  assert(storage.files.empty());
}
