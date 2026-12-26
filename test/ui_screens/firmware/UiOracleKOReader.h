#pragma once
#ifndef CROSSPOINT_UI_ORACLE
#error "KOReader fixture entry is only for ui_oracle"
#endif

#include <HalStorage.h>
#include <I18n.h>
#include <Memory.h>
#include <xp_book.h>
#include <xp_ffi.h>
#include <xp_ui_koreader.h>

#include <cstring>
#include <functional>
#include <string>
#include <string_view>

extern "C" void xp_ko_auth_fixture(bool signup, uint8_t phase);

extern "C" void xp_reader_sync_fixture(uint8_t phase, uint8_t message, void (*result)(void*));
void seedReaderSyncResult(void*);

// ManualSync opens only an existing book.bin. Feed the two public rows from
// fixtures.py::epub to the Rust package writer before the sync owner opens it.
// The three short streams fit in memory and use the normal cache format.
struct UiOracleSyncCache {
  struct Stream {
    uint8_t bytes[192];
    size_t size = 0, position = 0;
    bool opened = false;
  };
  Stream streams[4];
  static Stream& stream(void* context, uint32_t id) { return static_cast<UiOracleSyncCache*>(context)->streams[id]; }
  static uint32_t control(void* context, uint32_t id, uint32_t op) {
    auto& file = stream(context, id);
    switch (op) {
      case XP_PKG_OPEN_WRITE:
        file.size = 0;
        [[fallthrough]];
      case XP_PKG_OPEN_READ:
        file.position = 0;
        file.opened = true;
        return 1;
      case XP_PKG_CLOSE:
        file.opened = false;
        return 1;
      case XP_PKG_IS_OPEN:
        return file.opened;
      case XP_PKG_POSITION:
        return file.position;
      case XP_PKG_SIZE:
        return file.size;
      default:
        return 1;
    }
  }
  static size_t read(void* context, uint32_t id, uint8_t* bytes, size_t size) {
    auto& file = stream(context, id);
    if (!size || size > file.size - file.position) return 0;
    memcpy(bytes, file.bytes + file.position, size);
    file.position += size;
    return size;
  }
  static size_t write(void* context, uint32_t id, const uint8_t* bytes, size_t size) {
    auto& file = stream(context, id);
    if (!size || size > sizeof(file.bytes) - file.position) return 0;
    memcpy(file.bytes + file.position, bytes, size);
    file.position += size;
    if (file.size < file.position) file.size = file.position;
    return size;
  }
  static uint8_t seek(void* context, uint32_t id, uint32_t offset) {
    auto& file = stream(context, id);
    if (offset > file.size) return 0;
    file.position = offset;
    return 1;
  }
  static uint64_t sizes(void*, uint32_t op, uint32_t index, void*) {
    if (op == XP_BOOK_SIZE_OPEN_ZIP) return 1;
    // Uncompressed one.xhtml and two.xhtml in the stock Oracle.epub.
    if (op == XP_BOOK_SIZE_CACHED) return index == 0 ? 1319 : 311;
    return 0;
  }
  static XpPkgSpan span(std::string_view value) {
    return {reinterpret_cast<const uint8_t*>(value.data()), value.size()};
  }
  // Seed the known fixture directly. Each oracle run starts on a fresh card
  // without a legacy Oracle.epub directory.
  static std::string fixtureDirectory() {
    const std::string path = "/Oracle.epub";
    HalFile file = Storage.open(path.c_str());
    if (!file) return {};
    const auto bytes = file.fileSize64();
    const auto stamp = file.modificationTime();
    return "/.crosspoint/epub_" + std::to_string(std::hash<std::string>{}(path)) + "_" + std::to_string(bytes) + "_" +
           std::to_string(stamp);
  }
  bool prepare() {
    const auto dir = fixtureDirectory();
    if (dir.empty() || !Storage.ensureDirectoryExists(dir.c_str())) return false;
    XpPkgCache* cache = nullptr;
    if (xp_pkg_cache_create(&cache) != 0) return false;
    const std::unique_ptr<XpPkgCache, decltype(&xp_pkg_cache_destroy)> owner(cache, xp_pkg_cache_destroy);
    const XpPkgIo io{this, control, read, write, seek, sizes, nullptr};
    const auto step = [&](uint32_t op) { return xp_pkg_cache_control(cache, &io, op, nullptr) == 0; };
    const XpPkgSpan href[] = {span("one.xhtml"), span("two.xhtml")};
    const XpPkgSpan title[] = {span("First chapter"), span("Last chapter")};
    const XpPkgSpan metadata[] = {span("UI Oracle"), span("CrossPoint Test"), span("en"), {}, {}};
    if (!step(XP_PKG_BEGIN_OPF)) return false;
    for (const auto item : href) {
      if (xp_pkg_cache_entry(cache, &io, 0, {}, item, {}, 0, nullptr) != 0) return false;
    }
    if (!step(XP_PKG_END_OPF) || !step(XP_PKG_BEGIN_TOC)) return false;
    for (size_t i = 0; i < 2; ++i) {
      if (xp_pkg_cache_entry(cache, &io, 1, title[i], href[i], {}, 1, nullptr) != 0) return false;
    }
    if (!step(XP_PKG_END_TOC) || !step(XP_PKG_END_WRITE) || xp_pkg_cache_build(cache, &io, metadata, nullptr) != 0)
      return false;
    const auto& book = streams[XP_PKG_BOOK_FILE];
    return Storage.writeFileAtomic((dir + "/book.bin").c_str(), book.bytes, book.size);
  }
};

struct UiOracleKOReader {
  static void enter(GfxRenderer& renderer, MappedInputManager& input, std::string_view name) {
    if (name.starts_with("koauth-")) {
      const bool signup = name.starts_with("koauth-signup-");
      xp_ko_auth_fixture(signup, name.ends_with("-success")  ? XP_KO_AUTHENTICATED
                                 : name.ends_with("-failed") ? XP_KO_FAILED
                                                             : XP_KO_AUTHENTICATING);
      return;
    }
    XpKoPhase phase = XP_KO_SYNCING;
    XpKoMessage message = XP_KO_HASH;
    if (name == "kosync-fetch") message = XP_KO_FETCH;
    if (name == "kosync-clippings") message = XP_KO_CLIPPINGS;
    if (name == "kosync-uploading") {
      phase = XP_KO_UPLOADING;
      message = XP_KO_UPLOAD;
    }
    if (name == "kosync-uploaded") phase = XP_KO_UPLOADED;
    if (name == "kosync-synced") phase = XP_KO_SYNCHRONIZED;
    if (name == "kosync-missing") phase = XP_KO_MISSING;
    if (name == "kosync-credentials") phase = XP_KO_NO_CREDENTIALS;
    if (name == "kosync-failed") {
      phase = XP_KO_FAILED;
      message = XP_KO_HASH_FAILED;
    }
    if (name == "kosync-result") {
      phase = XP_KO_RESULT;
      auto cache = makeUniqueNoThrow<UiOracleSyncCache>();
      if (!cache || !cache->prepare()) return;
    }
    xp_reader_sync_fixture(phase, message, seedReaderSyncResult);
  }
};
