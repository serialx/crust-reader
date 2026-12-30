// Native sector adapter for the same patched SdFat as the firmware. All paths
// supplied by the application are resolved by FsVolume inside the test image.
#include <FsLib/FsLib.h>
#include <sys/stat.h>
#include <unistd.h>
#include <xp_ffi.h>
#include <xp_sd_physical.h>
#include <xp_settings.h>

#include "boot.h"
#include "folders.h"

namespace {
struct Image final : FsBlockDeviceInterface {
  int fd = -1;
  FILE* file = nullptr;
  Sector_t sectors{};
  bool refuse = false;
  bool isBusy() override { return false; }
  bool syncDevice() override { return fsync(fd) == 0; }
  Sector_t sectorCount() override { return sectors; }
  bool readSector(Sector_t s, uint8_t* out) override { return readSectors(s, out, 1); }
  bool writeSector(Sector_t s, const uint8_t* in) override { return writeSectors(s, in, 1); }
  bool readSectors(Sector_t s, uint8_t* out, size_t n) override {
    check(s <= sectors && n <= sectors - s, "card read range");
    return pread(fd, out, n * 512, off_t(s) * 512) == ssize_t(n * 512);
  }
  bool writeSectors(Sector_t s, const uint8_t* in, size_t n) override {
    check(s <= sectors && n <= sectors - s, "card write range");
    if (refuse) {
      std::puts("card refused sector write");
      return false;
    }
    return pwrite(fd, in, n * 512, off_t(s) * 512) == ssize_t(n * 512);
  }
  ~Image() {
    if (file) fclose(file);
  }
};
Image image;
FsVolume volume;

// Mirror the .bak recovery, .tmp close and publish order of
// freeink-sdk/libs/hardware/SDCardManager/src/SDCardManager.cpp:560-614.
bool recover(const char* path, const char* backup) {
  return !volume.exists(backup) || ((!volume.exists(path) || volume.remove(path)) && volume.rename(backup, path));
}

bool publish(const char* path, const char* tmp, const char* backup) {
  if (!recover(path, backup)) return false;
  const bool previous = volume.exists(path);
  if (previous && !volume.rename(path, backup)) return false;
  if (!volume.rename(tmp, path) || (previous && !volume.remove(backup))) {
    if (previous) recover(path, backup);
    return false;
  }
  return true;
}

std::string readFile(const char* path) {
  auto file = volume.open(path, O_RDONLY);
  if (!file && !volume.exists(path)) file = volume.open((std::string(path) + ".bak").c_str(), O_RDONLY);
  if (!file || file.size() > 50000) return {};
  std::string contents(file.size(), '\0');
  if (file.read(contents.data(), contents.size()) != int(contents.size())) return {};
  return contents;
}

static_assert(sizeof(FsFile*) <= sizeof(XpSdFileSlot) && alignof(FsFile*) <= alignof(XpSdFileSlot));
FsFile*& handle(XpSdFileSlot* slot) { return *std::launder(reinterpret_cast<FsFile**>(slot)); }

void list(FsFile& dir, const std::string& prefix) {
  FsFile entry;
  while (entry.openNext(&dir, O_RDONLY)) {
    char name[256];
    uint16_t date, time;
    check(entry.getName(name, sizeof(name)) && entry.getModifyDateTime(&date, &time), "card entry");
    const auto path = prefix + "/" + name;
    std::printf("entry %s %u %u %u\n", path.c_str(), unsigned(entry.size()), date, time);
    if (entry.isDirectory()) list(entry, path);
    entry.close();
  }
}
}  // namespace

extern "C" uint32_t millis() { return tick(); }

void mountCard(const char* path, bool refuse) {
  image.file = std::fopen(path, "r+b");
  if (image.file) image.fd = fileno(image.file);
  struct stat st{};
  check(image.fd >= 0 && !fstat(image.fd, &st) && st.st_size % 512 == 0, "image");
  image.sectors = st.st_size / 512;
  image.refuse = refuse;
  check(volume.begin(&image, true, 1), "mount partition");
  std::printf("free clusters %d\n", volume.freeClusterCount());
  auto root = volume.open("/");
  check(bool(root), "card root");
  list(root, "");
}

extern "C" {
void xp_store_init(void* p) {
  call(__func__);
  static_assert(sizeof(std::string) <= sizeof(XpStoreLoad::text) && alignof(std::string) <= alignof(uintptr_t));
  new (p) std::string();
}
void xp_store_destroy(std::string* p) {
  call(__func__);
  std::destroy_at(p);
}
bool xp_store_exists(const char* path) {
  call(__func__);
  std::printf("exists %s\n", path);
  return volume.exists(path);
}
XpStoreBytes xp_store_read(const char* path, std::string* text) {
  call(__func__);
  *text = readFile(path);
  return {reinterpret_cast<const uint8_t*>(text->c_str()), text->size()};
}
void xp_store_mkdir() {
  call(__func__);
  std::printf("mkdir existing %d\n", volume.mkdir("/.crosspoint"));
}
bool xp_store_write(const char* path, const std::string* data) {
  call(__func__);
  if (!cardWriteAtomic(path, reinterpret_cast<const uint8_t*>(data->data()), data->size())) return false;
  check(readFile(path) == *data, "reopen published document");
  return true;
}

void xp_native_sd_handle_init(XpSdFileSlot* slot) {
  call(__func__);
  new (slot) FsFile*(new FsFile);
}
void xp_native_sd_handle_destroy(XpSdFileSlot* slot) {
  call(__func__);
  delete handle(slot);
}
int32_t xp_native_sd_directory_open(XpSdFileSlot* slot, const char* path) {
  call(__func__);
  auto& dir = *handle(slot);
  dir = volume.open(path);
  return !dir ? 0 : dir.isDirectory() ? 1 : -1;
}
bool xp_native_sd_directory_next(XpSdFileSlot* slot, char* name, bool* directory, bool nameDirectories) {
  call(__func__);
  FsFile entry;
  if (!entry.openNext(handle(slot), O_RDONLY)) return false;
  *directory = entry.isDirectory();
  if (nameDirectories || !*directory) entry.getName(name, 128);
  entry.close();
  return true;
}
uint8_t xp_native_sd_file_open(XpSdFileSlot* slot, const char* path, uint32_t* size) {
  call(__func__);
  auto& file = *handle(slot);
  if (!file.open(&volume, path, O_RDONLY)) return 0;
  *size = file.size();
  return 1;
}
bool xp_native_sd_source_identity(const char* path, uint32_t* identity) {
  call(__func__);
  auto file = volume.open(path, O_RDONLY);
  if (!file) return false;
  // HalFile::sourceIdentity uses the same four little-endian FAT fields on C3.
  uint16_t date = 0, time = 0;
  file.getModifyDateTime(&date, &time);
  const uint64_t size = file.fileSize();
  const uint32_t fields[]{uint32_t(file.firstCluster()), uint32_t(size), uint32_t(size >> 32),
                          (uint32_t(date) << 16) | time};
  *identity = xp_crc32(reinterpret_cast<const uint8_t*>(fields), sizeof(fields));
  return true;
}
int32_t xp_native_sd_file_read(XpSdFileSlot* slot, uint8_t* bytes, size_t length) {
  call(__func__);
  return handle(slot)->read(bytes, length);
}
uint8_t xp_native_sd_file_seek(XpSdFileSlot* slot, uint32_t offset) {
  call(__func__);
  return handle(slot)->seekSet(offset);
}
void xp_native_sd_file_close(XpSdFileSlot* slot) {
  call(__func__);
  handle(slot)->close();
}
bool xp_web_sd_open(XpSdFileSlot* slot, const char* path) {
  call(__func__);
  *handle(slot) = volume.open(path);
  return bool(*handle(slot));
}
}

bool directoryNext(XpSdFileSlot* parent, XpSdFileSlot* entry) {
  return handle(entry)->openNext(handle(parent), O_RDONLY);
}
void directoryRewind(XpSdFileSlot* slot) { handle(slot)->rewind(); }
bool directoryIsFolder(XpSdFileSlot* slot) { return handle(slot)->isDirectory(); }
size_t directoryName(XpSdFileSlot* slot, char* name, size_t len) { return handle(slot)->getName(name, len); }
size_t cardPosition(XpSdFileSlot* slot) { return handle(slot)->curPosition(); }
// Same latched read bit as HalFile::hasReadError, including after seek.
bool cardReadError(XpSdFileSlot* slot) { return (handle(slot)->getError() & 0x02) != 0; }
size_t cardWrite(XpSdFileSlot* slot, const uint8_t* bytes, size_t count) { return handle(slot)->write(bytes, count); }
void cardFlush(XpSdFileSlot* slot) { handle(slot)->flush(); }
bool cardSeek(XpSdFileSlot* slot, size_t offset) { return handle(slot)->seekSet(offset); }
uint64_t cardFileSize(XpSdFileSlot* slot) { return handle(slot)->fileSize(); }
uint32_t cardModified(XpSdFileSlot* slot) {
  uint16_t date = 0, time = 0;
  if (!handle(slot)->getModifyDateTime(&date, &time) || !date) return 0;
  return (uint32_t(date) << 16) | time;
}
bool cardClose(XpSdFileSlot* slot) { return handle(slot)->close(); }
bool cardRemove(const char* path) { return volume.remove(path); }
bool cardRename(const char* from, const char* to) { return volume.rename(from, to); }
bool cardWriteAtomic(const char* path, const uint8_t* bytes, size_t size) {
  const auto backup = std::string(path) + ".bak";
  const auto tmp = std::string(path) + ".tmp";
  if (!recover(path, backup.c_str())) return false;
  auto file = volume.open(tmp.c_str(), O_RDWR | O_CREAT | O_TRUNC);
  if (!file) return false;
  const bool synced = file.write(bytes, size) == size && file.sync();
  const bool closed = file.close();
  if (!synced || !closed || !publish(path, tmp.c_str(), backup.c_str())) {
    volume.remove(tmp.c_str());
    return false;
  }
  return true;
}
bool cardOpenWrite(XpSdFileSlot* slot, const char* path) {
  auto& file = *handle(slot);
  file = volume.open(path, O_RDWR | O_CREAT | O_TRUNC);
  return bool(file);
}
bool cardMkdir(const char* path, bool parents) {
  call("cardMkdir");
  return volume.mkdir(path, parents);
}
bool cardRmdir(const char* path) { return volume.rmdir(path); }

// Mirror SDCardManager::removeDir. Keep the same name limit and stop on
// the first failed child. Every path is relative to the mounted FAT volume.
bool cardRemoveTree(const char* path) {
  auto dir = volume.open(path);
  if (!dir || !dir.isDirectory()) return false;
  auto child = dir.openNextFile();
  while (child) {
    char name[128];
    if (!child.getName(name, sizeof(name))) return false;
    std::string file = path;
    if (!file.ends_with('/')) file += '/';
    file += name;
    if (child.isDirectory()) {
      if (!cardRemoveTree(file.c_str())) return false;
    } else if (!volume.remove(file.c_str())) {
      return false;
    }
    child = dir.openNextFile();
  }
  return volume.rmdir(path);
}

bool cardExists(const char* path) { return volume.exists(path); }

uint64_t cardCapacity() { return uint64_t(volume.clusterCount()) * volume.bytesPerCluster(); }
bool cardUsage(uint64_t& out) {
  const int32_t free = volume.freeClusterCount();
  if (free < 0) return false;
  out = cardCapacity() - uint64_t(free) * volume.bytesPerCluster();
  return true;
}
