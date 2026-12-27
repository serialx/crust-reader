#include <components/lists/list.h>
#include <xp_json.h>
#include <xp_ui_updates.h>

#include <algorithm>
#include <atomic>
#include <numeric>
#include <string>
#include <vector>

#include "../Attempts.h"

using attempts::planted;
struct GfxRenderer {};
struct OtaUpdater {};
struct MappedInputManager {
  struct Labels {};
};
namespace fui = freeink::ui;
using StaticSemaphore_t = int;
using SemaphoreHandle_t = int;
int depth;
int xSemaphoreCreateRecursiveMutexStatic(int*) {
  puts("create");
  return 1;
}
void xSemaphoreTakeRecursive(int, int) { printf("take %d\n", ++depth); }
void xSemaphoreGiveRecursive(int) {
  assert(depth > 0);
  printf("give %d\n", depth--);
}
void vSemaphoreDelete(int) {
  assert(!depth);
  puts("delete");
}
constexpr int portMAX_DELAY = -1;

void bytes(const uint8_t* data, size_t n) {
  printf("%zu ", n);
  for (size_t i = 0; i < n; ++i) printf("%02x", data[i]);
  puts("");
}
std::string manifest;
bool failOpen, failUrl, removed;
int failRead, reads;
struct HalFile {
  size_t pos = 0;
  bool open = false;
  size_t size() { return manifest.size(); }
  size_t position() { return pos; }
  bool seek(size_t p) {
    assert(open);
    printf("seek %zu\n", p);
    pos = p;
    return true;
  }
  int read(uint8_t* dest, size_t n) {
    assert(open && pos + n <= size());
    size_t got = n - (++reads == failRead && n);
    printf("read %zu %zu %zu\n", pos, n, got);
    memcpy(dest, manifest.data() + pos, got);
    bytes(dest, got);
    pos += got;
    return int(got);
  }
  void close() {
    assert(open);
    open = false;
    puts("close");
  }
};
static_assert(sizeof(HalFile) <= 32 && alignof(HalFile) <= 8);
struct {
  bool openFileForRead(const char* tag, const char* path, HalFile& f) {
    printf("open %s %s %d\n", tag, path, failOpen);
    f.open = !failOpen;
    return f.open;
  }
  void remove(const char* path) {
    printf("remove %s\n", path);
    assert(!removed);
    removed = true;
  }
} Storage;
extern "C" bool xp_update_open_manifest(void*, void*, XpJsonInput*);
extern "C" void xp_update_close_manifest(void*, void*);
#ifdef LIVE
#include "Live.h"
#include "catalogue.inc"
#else
#define xp_update_allocate native_allocate
#include "catalogue.inc"
#undef xp_update_allocate
using Canvas = UpdateCanvas;
GfxRenderer renderer;
MappedInputManager mapped;
size_t arenaLen, fileCount;
extern "C" {
const char* parse_catalogue(Canvas*);
void lock_catalogue(Canvas* c) { xSemaphoreTakeRecursive(c->resourceMutex, portMAX_DELAY); }
void unlock_catalogue(Canvas* c) { xSemaphoreGiveRecursive(c->resourceMutex); }
}
#endif
extern "C" {
bool refuse_url() {
  printf("url refused %d\n", failUrl);
  return failUrl;
}
void parsed_url(const uint8_t* data, size_t len, size_t count, size_t groups) {
  printf("base %zu %zu ", count, groups);
  bytes(data, len);
}
void end_probe(void* file) {
  auto* f = static_cast<HalFile*>(file);
  assert(!f->open && removed);
  std::destroy_at(f);
  puts("end probe");
}
}
#ifndef LIVE
extern "C" {
// Rust usize is wider on this host. Keep the native allocation signature intact.
bool xp_update_allocate(Canvas* c, size_t bytes, size_t files, size_t groups, size_t families, CatalogLoan* loan) {
  printf("loan %zu %zu %zu %zu\n", bytes, files, groups, families);
  assert(bytes <= UINT32_MAX && files <= UINT32_MAX && groups <= 32 && families <= UINT32_MAX);
  arenaLen = bytes;
  fileCount = files;
  bool ok = native_allocate(c, bytes, files, groups, families, loan);
  printf("loan storage %d %d %d %d %d\n", ok, bool(loan->strings), bool(loan->files), bool(loan->groups),
         bool(loan->families));
  if (ok) {
    assert(loan->strings == c->stringArena_.get() && loan->files == c->files_.get());
    assert(loan->groups == c->scriptGroupLabels_.data() && loan->families == c->families_.data());
  }
  return ok;
}
}
void dump(const Canvas& c) {
  printf("owners %d %d %zu %zu %zu %zu %zu %d %d\n", bool(c.stringArena_), bool(c.files_),
         c.scriptGroupLabels_.capacity(), c.families_.capacity(), c.filteredIndices_.capacity(),
         c.rowLabels_.capacity(), c.rowItems_.capacity(), c.cachedPhase, c.rowsDirty_.load());
  if (c.stringArena_) {
    printf("arena ");
    bytes(reinterpret_cast<const uint8_t*>(c.stringArena_.get()), arenaLen);
  }
  if (c.files_)
    for (size_t i = 0; i < fileCount; ++i) {
      auto& f = c.files_[i];
      printf("file %u %u %u\n", f.name, f.size, f.crc32);
    }
  for (auto i : c.filteredIndices_) printf("visible %d\n", i);
  for (auto g : c.scriptGroupLabels_) printf("group %u\n", g);
  for (auto& f : c.families_)
    printf("family %u %u %u %u %u %u %d %d\n", f.name, f.description, f.fileStart, f.fileCount, f.totalSize,
           f.scriptMask, f.installed, f.hasUpdate);
}
const char* str(const char* p) { return p ? p : "<null>"; }
void paint(Canvas& c, int phase) {
  Canvas::ResourceLock guard(c);
  c.painting.phase = phase;
  int rows = 0, families = 0;
  xp_update_counts(&c, phase, &rows, &families);
  printf("phase %d %d %d %d %d %s\n", phase, rows, families, c.cachedPhase, c.rowsDirty_.load(),
         str(c.headerSubtitle()));
  XpUiSettingsRow before[40]{};
  for (int pass = 0; pass < 2; ++pass) {
    c.prepareRows();
    printf("paint %d %d %d %d\n", pass, c.cachedPhase, c.rowsDirty_.load(), c.paintedRowCount());
    if (phase != Canvas::GROUP_LIST && phase != Canvas::FAMILY_LIST) continue;
    assert(rows < 40 && c.paintedRowCount() == rows);
    for (int i = 0; i <= rows; ++i) {
      c.next.list.selected = i;
      XpUiSettingsRow row{};
      bool ok = c.row(i, row);
      bool same = row.label == before[i].label && row.subtitle == before[i].subtitle && row.value == before[i].value;
      for (auto s : {row.label, row.subtitle, row.value}) {
        if (s)
          bytes(reinterpret_cast<const uint8_t*>(s), strlen(s) + 1);
        else
          puts("null");
      }
      printf("row %d %d %d %u %d %d %d %d %d\n", i, ok, same, row.icon, row.toggle, row.checked, row.enabled,
             row.reserved, ok ? c.rowItems_[i].actionValue : -1);
      assert(ok == (i < rows));
      if (ok && pass) assert(same);
      before[i] = row;
      if (phase == Canvas::FAMILY_LIST) {
        printf("action %d %d %d %d %s\n", xp_update_index(&c, i), xp_update_visible(&c, i),
               xp_update_all_missing(&c, i + int(planted("all"))), xp_update_all_newer(&c, i),
               str(c.fontConfirmLabel()));
      }
    }
  }
}
void rows(Canvas& c, int status) {
  for (auto& l : c.labels) l = "label";
  c.labels[0] = "All fonts";
  c.labels[12] = "Delete";
  c.labels[15] = "Download";
  c.labels[17] = "Download all missing fonts";
  c.labels[23] = "Installed";
  c.labels[38] = "Update";
  c.labels[39] = "Update all installed fonts";
  c.labels[40] = "Update available";
  Canvas::ResourceLock guard(c);
  puts("reserve rows");
  xp_update_rows(&c);
  int j = 0;
  for (auto& f : c.families_) {
    int mode = status == 3 ? j++ % 3 : status;
    c.setFamilyStatus(f, mode > 0, mode == 2);
  }
  dump(c);
  paint(c, Canvas::WIFI_SELECTION);
  paint(c, Canvas::LOADING_MANIFEST);
  paint(c, Canvas::GROUP_LIST);
  for (int g = 0; g < c.groupListItemCount(); ++g) {
    c.painting.groups.selected = g;
    xp_update_filter(&c, g);
    for (size_t i = 0; i <= c.families_.size(); ++i) printf("index %zu %d\n", i, xp_update_visible(&c, i));
    printf("filter %d %d %zu %zu %d\n", g, c.specialRowCount(), c.totalDownloadSize(), c.totalUpdateSize(),
           xp_update_index(&c, -1));
    paint(c, Canvas::FAMILY_LIST);
    int first = xp_update_visible(&c, 0);
    if (first >= 0) {
      bool installed = !c.families_[first].installed;
      if (!planted("status") && !planted("late-status")) xp_update_status(&c, first, installed);
      paint(c, Canvas::FAMILY_LIST);
      if (planted("late-status")) xp_update_status(&c, first, installed);
      xp_update_status(&c, first, true);
      paint(c, Canvas::FAMILY_LIST);
    }
  }
  paint(c, Canvas::DOWNLOADING);
  paint(c, Canvas::FAMILY_LIST);
  paint(c, Canvas::COMPLETE);
  paint(c, Canvas::ERROR);
  dump(c);
}

#endif

std::string generate(int groups, int count) {
  std::string s = R"({"version":1,"baseUrl":"https://127.0.0.1/","scriptGroups":[)";
  for (int i = 0; i < groups; ++i) {
    if (i) s += ",";
    auto id = std::to_string(i);
    s += R"({"tag":"g)" + id + R"(","label":"group )" + id + R"("})";
  }
  s += R"(],"families":[)";
  for (int i = 0; i < count; ++i) {
    if (i) s += ",";
    auto id = std::to_string(i);
    s += R"({"name":"name )" + id + R"(","description":")" + (i % 2 ? "다국어" : "") + R"(","scripts":[)";
    if (i % 2 == 0) s += R"("g0","g\u0033\u0031","g32")";
    s += R"(],"files":[)";
    int sizes[] = {1023, 1024, 1048576, 1048575, 0};
    for (int j = 0; j < 1 + (i % 2); ++j) {
      if (j) s += ",";
      s += R"({"name":"part)" + id + R"(.cpfont","size":)" + std::to_string(sizes[(i + j) % 5]) +
           R"(,"crc32":4294967295})";
    }
    s += "]}";
  }
  return s + "]}";
}
#ifndef LIVE
void clear(Canvas& c) {
  puts("clear catalogue");
  xp_update_clear_rows(&c);
  if (planted("extra-clear")) xp_update_clear_rows(&c);
  dump(c);
  assert(!c.stringArena_ && !c.files_ && c.scriptGroupLabels_.empty() && c.families_.empty() &&
         c.filteredIndices_.empty());
}
#endif
void parse(int status = 0, int fail = 0, int expected = -1, int groups = 0) {
  printf("case U %zu %d %d %d %d %d\n", manifest.size(), status, fail, failOpen, failRead, failUrl);
  reads = 0;
  removed = false;
#ifdef LIVE
  attempts::observe(fail, [&] { exercise(status, expected, groups, -1); });
  assert(removed && !depth);
#else
  fileCount = arenaLen = 0;
  attempts::observe(fail, [&] {
    Canvas c("catalogue", renderer, mapped);
    const char* result = parse_catalogue(&c);
    printf("result %s %d\n", result, reads);
    assert(removed && !depth);
    dump(c);
    bool success = strcmp(result, "ok") == 0;
    if (expected >= 0) {
      assert(success && c.familyCount() == expected);
      assert(c.groupListItemCount() == 1 + std::min(groups, 32));
    } else {
      assert(!success);
    }
    if (success) rows(c, status);
    puts("end row loans");
    clear(c);
  });
#endif
}
#ifndef LIVE
// Keep throwing host STL allocations out of Rust frames. Exercise the same
// native reserve and row calls in isolation, once at each allocation ordinal.
void reserve(int groups, int count) {
  auto body = [&] {
    Canvas c("catalogue", renderer, mapped);
    CatalogLoan loan{};
    if (xp_update_allocate(&c, 64, count, groups, count, &loan)) {
      assert(loan.strings && loan.files && loan.groups && loan.families);
      rows(c, 3);
    }
    clear(c);
  };
  printf("case U sweep %d %d\n", groups, count);
  fileCount = arenaLen = 0;
  int n = attempts::observe(0, body);
  for (int i = 1; i <= n; ++i) {
    printf("case U reserve %d %d %d\n", groups, count, i);
    attempts::observe(i, body);
  }
}
#endif
int main(int argc, char** argv) {
  if (argc == 2 && strcmp(argv[1], "--abi") == 0) {
    printf("%zu %zu\n", sizeof(std::string), sizeof(fui::ListItem));
    return 0;
  }
#ifdef LIVE
  if (argc == 5) {
    attempts::fault = argv[1];
    int groups = atoi(argv[2]), count = atoi(argv[3]), fail = atoi(argv[4]);
    if (fail)
      printf("case U reserve %d %d %d\n", groups, count, fail);
    else
      printf("case U sweep %d %d\n", groups, count);
    attempts::observe(fail, [&] { exercise(3, 0, groups, count); });
    return 0;
  }
#endif
  attempts::fault = argc > 1 ? argv[1] : nullptr;
  for (int groups : {0, 1, 32, 33})
    for (int n : {0, 1, 2, 17, 33}) {
      manifest = generate(groups, n);
      for (int mode = 0; mode < 4; ++mode) parse(mode, 0, n, groups);
    }
  manifest = generate(2, 3);
  failOpen = true;
  parse();
  failOpen = false;
  failUrl = true;
  parse();
  failUrl = false;
  parse(0, 1);
  parse(0, 2);
  parse(0, 0, 3, 2);
  int n = reads;
  assert(n > 1);
  for (failRead = 1; failRead <= n; ++failRead) parse();
  failRead = 0;
  for (auto bad : {"{", R"({"version":2})", R"({"version":1,"families":[{"files":[{"size":2}]}]})",
                   R"({"version":1,"scriptGroups":[{"tag":""}]})"}) {
    manifest = bad;
    parse();
  }
  // A missing CRC reaches the fill pass after the loan, unlike broken JSON.
  manifest = generate(3, 4);
  manifest.replace(manifest.rfind("4294967295"), 10, "null");
  parse();
  manifest = generate(1, 1);
  manifest.erase(manifest.find("g0"), 2);
  parse();
#ifndef LIVE
  reserve(3, 4);
  reserve(6, 3);
#endif
}
