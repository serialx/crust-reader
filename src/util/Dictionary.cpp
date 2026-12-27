#include "Dictionary.h"

#include <Arduino.h>
#include <HalMemory.h>
#include <Logging.h>
#include <Memory.h>

#include <algorithm>
#include <cstdio>
#include <cstring>
#include <new>

#include "DictZip.h"
#include "DictionaryIo.h"
#include "DictionaryRegistry.h"

namespace {
static_assert(static_cast<uint8_t>(Dictionary::LookupResult::Found) == XP_DICTIONARY_LOOKUP_FOUND);
static_assert(static_cast<uint8_t>(Dictionary::LookupResult::NotFound) == XP_DICTIONARY_LOOKUP_NOT_FOUND);
static_assert(static_cast<uint8_t>(Dictionary::LookupResult::LowMemory) == XP_DICTIONARY_LOOKUP_LOW_MEMORY);
static_assert(static_cast<uint8_t>(Dictionary::LookupResult::Decompress) == XP_DICTIONARY_LOOKUP_DECOMPRESS);
static_assert(static_cast<uint8_t>(Dictionary::LookupResult::ReadError) == XP_DICTIONARY_LOOKUP_READ_ERROR);
static_assert(static_cast<uint8_t>(Dictionary::IndexResult::Ok) == XP_DICTIONARY_INDEX_OK);
static_assert(static_cast<uint8_t>(Dictionary::IndexResult::LowMemory) == XP_DICTIONARY_INDEX_LOW_MEMORY);
static_assert(static_cast<uint8_t>(Dictionary::IndexResult::ReadError) == XP_DICTIONARY_INDEX_READ_ERROR);
constexpr const char* DICT_TMP_FILE = "/.crosspoint/dict.tmp";
}  // namespace

XpDictionaryQuery Dictionary::query(const char* text, DictionaryBuffer* output, std::string* matched) {
  return {this, {reinterpret_cast<const uint8_t*>(text), text ? strlen(text) : 0}, output, matched};
}

extern "C" void xp_dict_syn_error(void* ctx) {
  LOG_ERR("DICT", "Synonym index build failed; synonyms disabled for %s",
          static_cast<Dictionary*>(ctx)->basePath.c_str());
}
bool Dictionary::buildPath(char* buf, size_t bufSize, const char* suffix) const {
  const int n = snprintf(buf, bufSize, "%s%s", basePath.c_str(), suffix);
  if (n < 0 || static_cast<size_t>(n) >= bufSize) {
    LOG_ERR("DICT", "Path too long: %s%s", basePath.c_str(), suffix);
    return false;
  }
  return true;
}

namespace {
struct OpenFiles {
  Dictionary& dictionary;
  const char* folder;
  std::string resolved;
  DictionaryRegistry::Context registry;
  HalFile ifo;
};
}  // namespace
extern "C" void xp_dict_open_init(void* dictionary, XpDictionaryView folder, XpDictionaryOpenStorage* storage,
                                  XpDictionaryOpen* out) {
  static_assert(sizeof(OpenFiles) <= sizeof(*storage) && alignof(OpenFiles) <= alignof(XpDictionaryOpenStorage));
  auto& dict = *static_cast<Dictionary*>(dictionary);
  ::new (storage) OpenFiles{dict, reinterpret_cast<const char*>(folder.data), {}, {}, {}};
  auto* context = std::launder(reinterpret_cast<OpenFiles*>(storage));
  context->registry.resolved = &context->resolved;
  dict.basePath.clear();
  *out = {context,
          DictionaryRegistry::services(context->registry),
          &dict.hasPlainDict,
          &dict.hasSyn,
          &dict.htmlDefinitions,
          &dict.inlineTypes};
}
extern "C" bool xp_dict_open_exists(void* ctx, uint8_t kind) {
  static constexpr const char* suffixes[] = {".idx", ".dict", ".dict.dz", ".syn"};
  static_assert(XP_DICTIONARY_EXISTS_INDEX == 0 && XP_DICTIONARY_EXISTS_PLAIN == 1 &&
                XP_DICTIONARY_EXISTS_COMPRESSED == 2 && XP_DICTIONARY_EXISTS_SYNONYMS == 3);
  static_assert(sizeof(suffixes) / sizeof(suffixes[0]) == XP_DICTIONARY_EXISTS_SYNONYMS + 1);
  return Storage.exists((static_cast<OpenFiles*>(ctx)->resolved + suffixes[kind]).c_str());
}
extern "C" bool xp_dict_open_ifo(void* ctx, XpDictionaryFile* file) {
  auto& c = *static_cast<OpenFiles*>(ctx);
  if (!Storage.openFileForRead("DICT", c.resolved + ".ifo", c.ifo)) return false;
  *file = dictionaryFile(c.ifo);
  return true;
}
extern "C" void xp_dict_open_close_ifo(void* ctx) { static_cast<OpenFiles*>(ctx)->ifo = HalFile{}; }
extern "C" size_t xp_dict_open_length(void* ctx) { return static_cast<OpenFiles*>(ctx)->resolved.size(); }
extern "C" bool xp_dict_open_allocate(void* ctx) {
  auto& c = *static_cast<OpenFiles*>(ctx);
  c.dictionary.entryList = makeUniqueNoThrow<DictEntryList>();
  return c.dictionary.entryList != nullptr;
}
extern "C" void xp_dict_open_finish(void* ctx) {
  auto& c = *static_cast<OpenFiles*>(ctx);
  c.dictionary.basePath = std::move(c.resolved);
}
extern "C" void xp_dict_open_diagnostic(void* ctx, uint8_t event, size_t n) {
  const auto& c = *static_cast<OpenFiles*>(ctx);
  switch (static_cast<DictionaryOpenEvent>(event)) {
    case DictionaryOpenEvent::MissingFolder:
      LOG_ERR("DICT", "No dictionary found in folder '%s'", c.folder ? c.folder : "");
      break;
    case DictionaryOpenEvent::MissingIndex:
      LOG_ERR("DICT", "%s.idx missing (compressed .idx.gz is not supported)", c.resolved.c_str());
      break;
    case DictionaryOpenEvent::MissingData:
      LOG_ERR("DICT", "%s has no .dict or .dict.dz", c.resolved.c_str());
      break;
    case DictionaryOpenEvent::Offsets64:
      LOG_ERR("DICT", "%s uses 64-bit index offsets (unsupported)", c.resolved.c_str());
      break;
    case DictionaryOpenEvent::PathLength:
      LOG_ERR("DICT", "Dictionary path too long (%u chars, max %u)", static_cast<unsigned>(n),
              static_cast<unsigned>(XP_DICTIONARY_PATH_BYTES - XP_DICTIONARY_LONGEST_SUFFIX_BYTES - 1));
      break;
    case DictionaryOpenEvent::Allocation:
      LOG_ERR("DICT", "Out of memory for the %u byte entry list", static_cast<unsigned>(sizeof(DictEntryList)));
      break;
  }
}
extern "C" void xp_dict_open_drop(void* ctx) { std::destroy_at(static_cast<OpenFiles*>(ctx)); }

namespace {
struct IndexFiles {
  std::string sourcePath, sidecarPath;
  HalFile source;
  std::unique_ptr<uint8_t[]> buffer;
  HalFile sidecar;
  unsigned long startMs;
};
}  // namespace
extern "C" void xp_dict_index_init(void* dictionary, bool syn, XpDictionaryIndexStorage* storage,
                                   XpDictionaryIndex* out) {
  static_assert(sizeof(IndexFiles) <= sizeof(*storage) && alignof(IndexFiles) <= alignof(XpDictionaryIndexStorage));
  const auto& base = static_cast<Dictionary*>(dictionary)->basePath;
  ::new (storage) IndexFiles{base + (syn ? ".syn" : ".idx"), base + (syn ? ".sidx" : ".qidx"), {}, {}, {}, 0};
  auto* c = std::launder(reinterpret_cast<IndexFiles*>(storage));
  *out = {c, dictionaryFile(c->source), dictionaryFile(c->sidecar)};
}
extern "C" bool xp_dict_index_open_source(void* ctx) {
  auto& c = *static_cast<IndexFiles*>(ctx);
  return Storage.openFileForRead("DICT", c.sourcePath, c.source);
}
extern "C" bool xp_dict_index_open_sidecar(void* ctx) {
  auto& c = *static_cast<IndexFiles*>(ctx);
  return Storage.openFileForRead("DICT", c.sidecarPath, c.sidecar);
}
extern "C" uint8_t xp_dict_index_start(void* ctx, uint8_t** buffer, size_t* length) {
  auto& c = *static_cast<IndexFiles*>(ctx);
  constexpr size_t CHUNK_BYTES = 4096;
  c.buffer = makeUniqueNoThrow<uint8_t[]>(CHUNK_BYTES);
  if (!c.buffer) {
    LOG_ERR("DICT", "OOM: %u byte index scan buffer", CHUNK_BYTES);
    return XP_DICTIONARY_INDEX_LOW_MEMORY;
  }
  if (!Storage.openFileForWrite("DICT", c.sidecarPath, c.sidecar)) return XP_DICTIONARY_INDEX_READ_ERROR;
  *buffer = c.buffer.get();
  *length = CHUNK_BYTES;
  c.startMs = millis();
  return XP_DICTIONARY_INDEX_OK;
}
extern "C" void xp_dict_index_finish(void* ctx, uint8_t status, const XpDictionaryScan* scan) {
  auto& c = *static_cast<IndexFiles*>(ctx);
  if (status == XP_DICTIONARY_SCAN_OK) {
    LOG_INF("DICT", "Indexed %lu entries (%lu samples) from %s in %lu ms", static_cast<unsigned long>(scan->entryCount),
            static_cast<unsigned long>(scan->sampleCount), c.sourcePath.c_str(), millis() - c.startMs);
    return;
  }
  if (status == XP_DICTIONARY_SCAN_READ_ERROR)
    LOG_ERR("DICT", "Index scan read failed at %lu", static_cast<unsigned long>(scan->position));
  LOG_ERR("DICT", "Index build failed, removing %s", c.sidecarPath.c_str());
  c.sidecar.close();
  Storage.remove(c.sidecarPath.c_str());
}
extern "C" void xp_dict_index_drop(void* ctx) { std::destroy_at(static_cast<IndexFiles*>(ctx)); }

namespace {
struct DataFiles {
  Dictionary& dictionary;
  DictionaryBuffer& out;
  HalFile data, tmp;
  char path[XP_DICTIONARY_PATH_BYTES]{};
  DictionaryBuffer decoded;
};
}  // namespace
extern "C" void xp_dict_data_init(void* dictionary, void* output, XpDictionaryLocation location, bool append,
                                  XpDictionaryDataStorage* storage, XpDictionaryDefinition* descriptor) {
  static_assert(sizeof(DataFiles) <= sizeof(*storage) && alignof(DataFiles) <= alignof(XpDictionaryDataStorage));
  auto& dict = *static_cast<Dictionary*>(dictionary);
  auto& out = *static_cast<DictionaryBuffer*>(output);
  ::new (storage) DataFiles{dict, out, {}, {}, {}, {}};
  auto* context = std::launder(reinterpret_cast<DataFiles*>(storage));
  *descriptor = {context,           dictionaryFile(context->data), location.offset, location.size,    location.found,
                 dict.hasPlainDict, dict.htmlDefinitions,          append,          dict.inlineTypes, out.size(),
                 out.capacity()};
}
extern "C" size_t xp_dict_heap() { return ESP.getMaxAllocHeap(); }
extern "C" bool xp_dict_data_open(void* ctx, uint8_t kind) {
  auto& c = *static_cast<DataFiles*>(ctx);
  if (static_cast<DictionaryDataOpen>(kind) == DictionaryDataOpen::Temporary)
    return Storage.openFileForRead("DICT", DICT_TMP_FILE, c.data);
  if (!c.dictionary.buildPath(
          c.path, sizeof(c.path),
          static_cast<DictionaryDataOpen>(kind) == DictionaryDataOpen::Plain ? ".dict" : ".dict.dz"))
    return false;
  if (static_cast<DictionaryDataOpen>(kind) == DictionaryDataOpen::Plain)
    return Storage.openFileForRead("DICT", c.path, c.data);
  c.tmp = Storage.open(DICT_TMP_FILE, O_WRITE | O_CREAT | O_TRUNC);
  if (!c.tmp) {
    LOG_ERR("DICT", "Failed to open %s", DICT_TMP_FILE);
    return false;
  }
  return true;
}
extern "C" bool xp_dict_data_open_zip(void* ctx, XpDictionaryZip* zip) {
  auto& c = *static_cast<DataFiles*>(ctx);
  return DictZip::openInput(c.path, c.data, c.tmp, zip);
}
extern "C" void xp_dict_data_close_tmp(void* ctx) {
  auto& c = *static_cast<DataFiles*>(ctx);
  c.data = HalFile{};
  c.tmp = HalFile{};
}
extern "C" uint8_t* xp_dict_data_resize(void* ctx, size_t size, bool assign) {
  auto& out = static_cast<DataFiles*>(ctx)->out;
  if (assign) out.resize(0);
  return reinterpret_cast<uint8_t*>(out.resize(size));
}
extern "C" uint8_t* xp_dict_data_decoded(void* ctx, size_t length) {
  auto& decoded = static_cast<DataFiles*>(ctx)->decoded;
  return reinterpret_cast<uint8_t*>(decoded.resize(length));
}
extern "C" void xp_dict_data_commit_decoded(void* ctx) {
  auto& c = *static_cast<DataFiles*>(ctx);
  c.out = std::move(c.decoded);
}
extern "C" void xp_dict_data_diagnostic(void* ctx, uint8_t event, uint32_t a, uint32_t b, uint32_t c) {
  switch (static_cast<DictionaryDefinitionEvent>(event)) {
    case DictionaryDefinitionEvent::InvalidField:
      LOG_ERR("DICT", "Invalid inline definition field");
      break;
    case DictionaryDefinitionEvent::DecodedCap:
      LOG_INF("DICT", "Decoded definition exceeds byte limit");
      break;
    case DictionaryDefinitionEvent::Empty:
      LOG_ERR("DICT", "Zero-length definition entry");
      break;
    case DictionaryDefinitionEvent::CombinedCap:
      LOG_ERR("DICT", "Combined definition exceeds %lu bytes", static_cast<unsigned long>(a));
      break;
    case DictionaryDefinitionEvent::LowHeap:
      LOG_ERR("DICT", "Low heap for %lu byte definition", static_cast<unsigned long>(a));
      break;
    case DictionaryDefinitionEvent::Temporary:
      break;
    case DictionaryDefinitionEvent::Extract:
      LOG_ERR("DICT", "dictzip extraction failed for %s (error %d)",
              static_cast<DataFiles*>(ctx)->dictionary.basePath.c_str(), static_cast<int>(a));
      break;
    case DictionaryDefinitionEvent::Bounds:
      LOG_ERR("DICT", "Definition out of bounds (%lu+%lu > %lu)", static_cast<unsigned long>(a),
              static_cast<unsigned long>(b), static_cast<unsigned long>(c));
      break;
    case DictionaryDefinitionEvent::Seek:
      LOG_ERR("DICT", "Seek to %lu failed", static_cast<unsigned long>(a));
      break;
    case DictionaryDefinitionEvent::Fallback:
      LOG_ERR("DICT", "Low heap for %lu byte definition fallback", static_cast<unsigned long>(a));
      break;
  }
}
extern "C" size_t xp_dict_data_output_length(void* ctx) { return static_cast<DataFiles*>(ctx)->out.size(); }
extern "C" void xp_dict_data_drop(void* ctx) { std::destroy_at(static_cast<DataFiles*>(ctx)); }

namespace {
struct SearchFiles {
  Dictionary& dictionary;
  DictionaryBuffer& definition;
  std::string& matched;
  HalFile files[4];
  const char* headword;
  XpDictionaryLocation location;
};
}  // namespace
extern "C" void xp_dict_search_init(const XpDictionaryQuery* query, XpDictionarySearchStorage* storage,
                                    XpDictionaryLookup* out) {
  static_assert(sizeof(SearchFiles) <= sizeof(*storage) && alignof(SearchFiles) <= alignof(XpDictionarySearchStorage));
  auto& dict = *static_cast<Dictionary*>(query->dictionary);
  ::new (storage) SearchFiles{
      dict, *static_cast<DictionaryBuffer*>(query->output), *static_cast<std::string*>(query->matched), {}, nullptr,
      {}};
  auto* context = std::launder(reinterpret_cast<SearchFiles*>(storage));
  const auto heap = HalMemory::getDefaultHeap();
  *out = {context,
          query->text.length + 1,
          sizeof(std::string),
          heap.freeBytes,
          heap.largestBlockBytes,
          dict.isOpen(),
          dict.entryList != nullptr,
          dict.hasSyn,
          dict.htmlDefinitions,
          dict.entryList ? &dict.entryList->count_ : nullptr,
          reinterpret_cast<uint8_t*>(dict.wordBuf),
          {dictionaryFile(context->files[0]), dictionaryFile(context->files[1]), dictionaryFile(context->files[2]),
           dictionaryFile(context->files[3])}};
}
extern "C" bool xp_dict_search_open_file(void* ctx, uint8_t slot) {
  auto& c = *static_cast<SearchFiles*>(ctx);
  static constexpr const char* suffixes[] = {".idx", ".qidx", ".syn", ".sidx"};
  static_assert(XP_DICTIONARY_SESSION_INDEX == 0 && XP_DICTIONARY_SESSION_SAMPLES == 1 &&
                XP_DICTIONARY_SESSION_SYNONYMS == 2 && XP_DICTIONARY_SESSION_SYNONYM_SAMPLES == 3);
  static_assert(sizeof(suffixes) / sizeof(suffixes[0]) == XP_DICTIONARY_SESSION_SYNONYM_SAMPLES + 1);
  static_assert(sizeof(c.files) / sizeof(c.files[0]) == sizeof(suffixes) / sizeof(suffixes[0]));
  char path[XP_DICTIONARY_PATH_BYTES];
  return c.dictionary.buildPath(path, sizeof(path), suffixes[slot]) &&
         Storage.openFileForRead("DICT", path, c.files[slot]);
}
extern "C" void xp_dict_search_close_file(void* ctx, uint8_t slot) {
  static_cast<SearchFiles*>(ctx)->files[slot].close();
}
extern "C" void xp_dict_search_syn_error(void* ctx) {
  LOG_ERR("DICT", "Synonym index unusable for %s; synonyms skipped",
          static_cast<SearchFiles*>(ctx)->dictionary.basePath.c_str());
}
extern "C" void xp_dict_search_seek_error(void*, bool synonym, uint32_t at) {
  if (synonym)
    LOG_ERR("DICT", "Synonym seek to %lu failed", static_cast<unsigned long>(at));
  else
    LOG_ERR("DICT", "Index seek to %lu failed", static_cast<unsigned long>(at));
}
extern "C" bool xp_dict_entry_allocate(void* ctx, size_t bytes) {
  auto& list = *static_cast<SearchFiles*>(ctx)->dictionary.entryList;
  auto buffer = makeUniqueNoThrow<char[]>(bytes);
  if (!buffer) return false;
  auto& entry = list.entries_[list.count_];
  entry.headword = std::move(buffer);
  entry.headwordCapacity = bytes;
  return true;
}
extern "C" void xp_dict_entry_finish(void* ctx) {
  auto& c = *static_cast<SearchFiles*>(ctx);
  auto& entry = c.dictionary.entryList->entries_[c.dictionary.entryList->count_++];
  memcpy(entry.headword.get(), c.headword, strlen(c.headword) + 1);
  entry.location = {c.location.offset, c.location.size, c.location.found, c.location.readError};
}
extern "C" void xp_dict_search_prepare_append(void* ctx, const uint8_t* word, XpDictionaryLocation location,
                                              XpDictionaryAppend* append) {
  auto& c = *static_cast<SearchFiles*>(ctx);
  c.headword = reinterpret_cast<const char*>(word);
  c.location = location;
  auto& list = *c.dictionary.entryList;
  const auto heap = HalMemory::getDefaultHeap();
  *append = {ctx,
             list.count_,
             list.kMaxEntries,
             list.count_ < list.kMaxEntries ? list.entries_[list.count_].headwordCapacity : 0,
             strlen(c.headword) + 1,
             heap.freeBytes,
             heap.largestBlockBytes};
}
extern "C" void xp_dict_search_append_error(void* ctx, uint8_t status, size_t bytes) {
  if (status == XP_DICTIONARY_APPEND_FULL) {
    const auto& list = *static_cast<SearchFiles*>(ctx)->dictionary.entryList;
    LOG_ERR("DICT", "Entry list full at %u entries", static_cast<unsigned>(list.size()));
  } else {
    LOG_ERR("DICT", "Low heap for %u byte headword", static_cast<unsigned>(bytes));
  }
}
extern "C" XpDictionaryView xp_dict_search_headword(void* ctx, size_t index) {
  const char* head = static_cast<SearchFiles*>(ctx)->dictionary.entryList->at(index).headword.get();
  return {reinterpret_cast<const uint8_t*>(head), strlen(head)};
}
extern "C" void xp_dict_search_close(void* ctx) {
  auto& c = *static_cast<SearchFiles*>(ctx);
  for (size_t i = 4; i; --i) c.files[i - 1] = HalFile{};
}
extern "C" void xp_dict_search_title(void* ctx, XpDictionaryView title) {
  static_cast<SearchFiles*>(ctx)->matched.assign(reinterpret_cast<const char*>(title.data), title.length);
}
extern "C" XpDictionaryLocation xp_dict_location(void* ctx, size_t index) {
  const auto& location = static_cast<SearchFiles*>(ctx)->dictionary.entryList->at(index).location;
  return {location.offset, location.size, location.found, location.readError};
}
extern "C" uint8_t* xp_dict_search_resize(void* ctx, size_t reserve, size_t length, size_t* capacity) {
  auto& out = static_cast<SearchFiles*>(ctx)->definition;
  if (!length) out.resize(0);
  if (!out.reserve(reserve)) return nullptr;
  *capacity = out.capacity();
  return reinterpret_cast<uint8_t*>(out.resize(length));
}
extern "C" void xp_dict_search_diagnostic(void*, uint8_t event, uint32_t a, uint32_t b) {
  switch (static_cast<DictionaryLookupEvent>(event)) {
    case DictionaryLookupEvent::SkipEntry:
      LOG_INF("DICT", "Definition does not fit; skipping entry");
      break;
    case DictionaryLookupEvent::WorkingSet:
      LOG_ERR("DICT", "Low heap for lookup (%u byte working set)", static_cast<unsigned>(a));
      break;
    case DictionaryLookupEvent::MissingEntries:
      LOG_ERR("DICT", "No entry list for the open dictionary");
      break;
    case DictionaryLookupEvent::FirstCap:
      LOG_INF("DICT", "First definition fills the cap; omitting labels and later entries");
      break;
    case DictionaryLookupEvent::CombinedCap:
      LOG_INF("DICT", "Combined definitions stop at the %lu byte cap: %u of %u entries shown",
              static_cast<unsigned long>(XP_DICTIONARY_MAX_DEFINITION_BYTES), static_cast<unsigned>(a),
              static_cast<unsigned>(b));
      break;
    case DictionaryLookupEvent::LowHeap:
      LOG_ERR("DICT", "Low heap for combined %lu byte definition", static_cast<unsigned long>(a));
      break;
  }
}
extern "C" void xp_dict_search_drop(void* ctx) { std::destroy_at(static_cast<SearchFiles*>(ctx)); }
