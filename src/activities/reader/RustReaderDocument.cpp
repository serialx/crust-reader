#include "RustReaderDocument.h"

#include <HalStorage.h>
#include <esp_rom_md5.h>

#include <new>

namespace {
struct DocumentIo {
  HalFile file;
  md5_context_t digest;
};
static_assert(sizeof(DocumentIo) <= 32 * sizeof(uintptr_t));
static_assert(alignof(DocumentIo) <= alignof(uintptr_t));
}  // namespace

extern "C" {
void xp_doc_init(void* storage) { new (storage) DocumentIo; }
void xp_doc_drop(void* storage) { static_cast<DocumentIo*>(storage)->~DocumentIo(); }
bool xp_doc_open(void* storage, const uint8_t* path) {
  return Storage.openFileForRead("KODoc", reinterpret_cast<const char*>(path), static_cast<DocumentIo*>(storage)->file);
}
uint32_t xp_doc_size(void* storage) { return static_cast<DocumentIo*>(storage)->file.fileSize(); }
bool xp_doc_seek(void* storage, uint32_t offset) { return static_cast<DocumentIo*>(storage)->file.seekSet(offset); }
int32_t xp_doc_read(void* storage, uint8_t* bytes, uint32_t count) {
  return static_cast<DocumentIo*>(storage)->file.read(bytes, count);
}
void xp_doc_begin(void* storage) { esp_rom_md5_init(&static_cast<DocumentIo*>(storage)->digest); }
void xp_doc_add(void* storage, const uint8_t* bytes, uint32_t count) {
  esp_rom_md5_update(&static_cast<DocumentIo*>(storage)->digest, bytes, count);
}
void xp_doc_finish(void* storage, uint8_t* output) {
  esp_rom_md5_final(output, &static_cast<DocumentIo*>(storage)->digest);
}
}
