#include "DictZip.h"

#include <Arduino.h>  // ESP.getMaxAllocHeap for the pre-reserve heap guard
#include <Memory.h>

#include "DictionaryIo.h"

// Both the plain dictionary and dictzip lend their open HalFiles to Rust.
// The owner controls construction, closing and destruction.
extern "C" int32_t xp_dict_file_read(void* file, uint8_t* out, size_t length) {
  return static_cast<HalFile*>(file)->read(out, length);
}
extern "C" size_t xp_dict_file_write(void* file, const uint8_t* bytes, size_t length) {
  return static_cast<HalFile*>(file)->write(bytes, length);
}
extern "C" bool xp_dict_file_seek(void* file, size_t offset) { return static_cast<HalFile*>(file)->seekSet(offset); }
extern "C" size_t xp_dict_file_position(void* file) { return static_cast<HalFile*>(file)->position(); }
extern "C" size_t xp_dict_file_size(void* file) { return static_cast<HalFile*>(file)->fileSize(); }

namespace DictZip {
namespace {
static_assert(static_cast<uint8_t>(ExtractError::None) == XP_DICTIONARY_ZIP_OK);
static_assert(static_cast<uint8_t>(ExtractError::LowMemory) == XP_DICTIONARY_ZIP_LOW_MEMORY);
static_assert(static_cast<uint8_t>(ExtractError::ReadError) == XP_DICTIONARY_ZIP_READ_ERROR);
static_assert(static_cast<uint8_t>(ExtractError::Decompress) == XP_DICTIONARY_ZIP_DECOMPRESS);
}  // namespace

bool openInput(const char* path, HalFile& file, HalFile& output, XpDictionaryZip* zip) {
  if (!Storage.openFileForRead("DICTZIP", path, file)) return false;
  *zip = {dictionaryFile(file), dictionaryFile(output), []() -> size_t { return ESP.getMaxAllocHeap(); },
          [](size_t n) { return makeUniqueNoThrow<uint8_t[]>(n).release(); },
          [](uint8_t* p) { std::unique_ptr<uint8_t[]> owned(p); }};
  return true;
}

// Only the host dictionary oracles still call the legacy convenience API.
#ifndef ARDUINO
constexpr size_t CHUNK_TABLE_HEAP_HEADROOM_BYTES = 1024;

bool parse(HalFile& file, Info* info, ExtractError* outError) {
  if (outError) *outError = ExtractError::None;
  if (!info) {
    if (outError) *outError = ExtractError::Decompress;
    return false;
  }
  *info = {};
  XpDictZipInfo result{};
  const auto input = dictionaryFile(file);
  const XpDictZipTable table{
      &info->chunkOffsets,
      [](void* ctx, size_t count) {
        if (ESP.getMaxAllocHeap() < count * sizeof(uint32_t) + CHUNK_TABLE_HEAP_HEADROOM_BYTES) return false;
        static_cast<std::vector<uint32_t>*>(ctx)->reserve(count);
        return true;
      },
      [](void* ctx, uint32_t value) { static_cast<std::vector<uint32_t>*>(ctx)->push_back(value); }};
  const auto status = static_cast<ExtractError>(xp_dictzip_parse(&input, &result, &table));
  info->dataOffset = result.dataOffset;
  info->totalSize = result.totalSize;
  info->chunkLength = result.chunkLength;
  info->valid = result.valid;
  if (outError) *outError = status;
  return status == ExtractError::None;
}

bool extractEntry(const char* path, uint32_t offset, uint32_t size, HalFile& outFile, ExtractError* outError) {
  HalFile input;
  XpDictionaryZip zip;
  ExtractError error = ExtractError::None;
  if (size != 0) {
    error = openInput(path, input, outFile, &zip) ? static_cast<ExtractError>(xp_dictionary_extract(&zip, offset, size))
                                                  : ExtractError::ReadError;
  }
  if (outError) *outError = error;
  return error == ExtractError::None;
}
#endif  // !ARDUINO
}  // namespace DictZip
