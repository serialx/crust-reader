#include <HalStorage.h>
#include <WiFi.h>
#include <esp_ota_ops.h>

#include "CrossPointSettings.h"
#include "FontManifestReader.h"
#include "UpdateCanvas.h"
#include "network/FirmwareFlasher.h"
#include "util/BookCacheUtils.h"

extern "C" {
void xp_update_station() { WiFi.mode(WIFI_STA); }
void xp_update_restart() { ESP.restart(); }
void xp_update_error(UpdateCanvas* c, const char* msg, const char* detail) {
  c->errorMessage_.assign(msg).append(detail);
}
void xp_update_counts(const UpdateCanvas* c, uint8_t phase, int* rows, int* families) {
  *families = c->familyCount();
  *rows = phase == UpdateCanvas::GROUP_LIST    ? c->groupListItemCount()
          : phase == UpdateCanvas::FAMILY_LIST ? c->listItemCount()
                                               : 0;
}
void xp_update_check(UpdateCanvas* c, void* storage, XpReleaseCheck* job) { c->updater.prepareCheck(storage, job); }
void xp_update_install(UpdateCanvas* c, void* storage, XpReleaseInstall* job, OtaUpdater::ProgressCallback progress,
                       void* owner) {
  c->updater.prepareInstall(storage, job, progress, owner);
}
void xp_update_end_ota(void* storage) { OtaUpdater::destroy(storage); }
bool xp_update_newer(UpdateCanvas* c) { return c->updater.isUpdateNewer(); }
void xp_update_sizes(UpdateCanvas* c, uint32_t* done, uint32_t* total) {
  *done = c->updater.getProcessedSize();
  *total = c->updater.getTotalSize();
}

bool xp_update_probe(void* storage, const char* path, uint32_t* size) {
  static_assert(sizeof(HalFile) <= 32 && alignof(HalFile) <= 8);
  auto& file = *new (storage) HalFile;
  if (!Storage.openFileForRead("FW", path, file) || !file) return false;
  *size = file.fileSize();
  file.close();
  return true;
}
void xp_update_end_probe(void* storage) { std::destroy_at(static_cast<HalFile*>(storage)); }
uint32_t xp_update_partition() {
  const auto* dest = esp_ota_get_next_update_partition(nullptr);
  return dest ? dest->size : 0;
}
void xp_update_validation(void* storage, XpImageValidation* job, const char* path, uint32_t limit) {
  firmware_flash::prepareValidation(storage, job, path, limit);
}
void xp_update_write(void* storage, XpImageWrite* job, const char* path, firmware_flash::ProgressCb progress,
                     void* owner) {
  firmware_flash::prepareWrite(storage, job, path, progress, owner);
}
void xp_update_end_flash(void* storage) { firmware_flash::destroy(storage); }

bool xp_update_cache_open(void* storage) {
  auto& root = *new (storage) HalFile(Storage.open("/.crosspoint"));
  if (root && root.isDirectory()) return true;
  if (root) root.close();
  return false;
}
bool xp_update_cache_next(void* storage, char* name, bool* cache) {
  auto file = static_cast<HalFile*>(storage)->openNextFile();
  if (!file) return false;
  file.getName(name, 128);
  *cache = file.isDirectory() && isBookCacheDirectoryName(name);
  file.close();
  return true;
}
bool xp_update_cache_remove(const char* name) {
  String path = "/.crosspoint/" + String(name);
  return Storage.removeDir(path.c_str());
}
void xp_update_cache_close(void* storage, UpdateCanvas* c, uint32_t ok, uint32_t failed) {
  static_cast<HalFile*>(storage)->close();
  c->clearedCount = ok;
  c->failedCount = failed;
}
}

struct CatalogLoan {
  char* strings;
  UpdateCanvas::ManifestFile* files;
  uint32_t* groups;
  UpdateCanvas::ManifestFamily* families;
};
extern "C" {
const char* xp_update_url() { return FONT_MANIFEST_URL; }
bool xp_update_open_manifest(void* file, void* reader, XpJsonInput* input) {
  static_assert(sizeof(FontManifestReader) <= 64 && alignof(FontManifestReader) <= 8);
  auto& f = *new (file) HalFile;
  if (!Storage.openFileForRead("FONT", "/fonts_manifest.tmp", f)) return false;
  *input = (new (reader) FontManifestReader(f))->source();
  return true;
}
void xp_update_close_manifest(void* file, void* reader) {
  if (reader) {
    std::destroy_at(static_cast<FontManifestReader*>(reader));
    static_cast<HalFile*>(file)->close();
  }
  Storage.remove("/fonts_manifest.tmp");
}
bool xp_update_allocate(UpdateCanvas* c, uint32_t bytes, uint32_t files, uint32_t groups, uint32_t families,
                        CatalogLoan* loan) {
  static_assert(sizeof(UpdateCanvas::ManifestFamily) == 28 && sizeof(UpdateCanvas::ManifestFile) == 12);
  c->stringArena_ = makeUniqueNoThrow<char[]>(bytes);
  c->files_ = makeUniqueNoThrow<UpdateCanvas::ManifestFile[]>(files);
  if (!c->stringArena_ || !c->files_) return false;
  c->scriptGroupLabels_.resize(groups);
  c->families_.resize(families);
  c->filteredIndices_.reserve(families);
  loan->strings = c->stringArena_.get();
  loan->files = c->files_.get();
  loan->groups = c->scriptGroupLabels_.data();
  loan->families = c->families_.data();
  return true;
}
void xp_update_rows(UpdateCanvas* c) {
  const size_t n = std::max(c->families_.size() + 2, c->scriptGroupLabels_.size() + 1);
  c->rowLabels_.reserve(n);
  c->rowItems_.reserve(n);
  c->rowsDirty_ = true;
}
void xp_update_clear_rows(UpdateCanvas* c) { c->clearManifest(); }
void xp_update_filter(UpdateCanvas* c, int group) {
  c->buildFilteredIndices(group);
  c->rowsDirty_ = true;
}
int xp_update_index(const UpdateCanvas* c, int row) { return c->familyIndexFromList(row); }
bool xp_update_all_missing(const UpdateCanvas* c, int row) { return c->isDownloadAllRow(row); }
bool xp_update_all_newer(const UpdateCanvas* c, int row) { return c->isUpdateAllRow(row); }
int xp_update_visible(UpdateCanvas* c, size_t i) {
  return i < c->filteredIndices_.size() ? c->filteredIndices_[i] : -1;
}
void xp_update_status(UpdateCanvas* c, int index, bool installed) {
  c->setFamilyStatus(c->families_[index], installed, false);
}
bool xp_update_active(const char* name) {
  return strcasecmp(name, SETTINGS.uiFontFamilyName) == 0 || strcasecmp(name, SETTINGS.sdFontFamilyName) == 0;
}
bool xp_update_delete(const char* name, bool* changed) {
  return FontInstaller::deleteFamily(name, *changed) == FontInstaller::Error::OK;
}
bool xp_update_directory(const char* root, const char* name) { return FontInstaller::ensureFamilyDirAt(root, name); }
void xp_update_filename(const char* root, const char* family, const char* file, char* path) {
  snprintf(path, 128, "%s/%s/%s", root, family, file);
}
bool xp_update_matches(const char* path, uint32_t size) {
  HalFile f;
  if (!Storage.openFileForRead("FONT", path, f)) return false;
  auto actual = f.fileSize();
  f.close();
  return actual == size;
}
bool xp_update_crc(const char* path, uint32_t* crc) { return UpdateCanvas::computeFileCrc32(path, *crc); }
bool xp_update_magic(const char* path) { return FontInstaller::validateCpfontFile(path); }
}
