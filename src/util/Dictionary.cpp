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

XpDictionaryRequest Dictionary::request(const char* text, DictionaryBuffer* output, std::string* matched) {
  static constexpr XpDictionaryOps ops{openResources, indexResources,
                                       [](void* ctx) {
                                         LOG_ERR("DICT", "Synonym index build failed; synonyms disabled for %s",
                                                 static_cast<Dictionary*>(ctx)->basePath.c_str());
                                       },
                                       lookupResources, definitionResources};
  return {&ops,    this,     {reinterpret_cast<const uint8_t*>(text), text ? strlen(text) : 0},
          output,  matched,  nullptr,
          nullptr, isOpen(), hasSyn};
}

bool Dictionary::open(const char* folderName) {
  const auto io = request(folderName);
  return xp_dictionary_open(&io);
}
bool Dictionary::needsIndex() {
  const auto io = request();
  return xp_dictionary_index(&io, false) != 0;
}
bool Dictionary::buildIndex(void (*yieldFn)(void*), void* ctx, IndexResult* outResult) {
  auto io = request();
  io.yieldFn = yieldFn;
  io.yieldCtx = ctx;
  const auto result = static_cast<IndexResult>(xp_dictionary_index(&io, true));
  if (outResult) *outResult = result;
  return result == IndexResult::Ok;
}
bool Dictionary::lookup(const char* word, DictionaryBuffer& definitionOut, std::string& matchedHeadwordOut,
                        LookupResult* outResult) {
  const auto io = request(word, &definitionOut, &matchedHeadwordOut);
  const auto result = static_cast<LookupResult>(xp_dictionary_lookup(&io));
  if (outResult) *outResult = result;
  return result == LookupResult::Found;
}

void Dictionary::openResources(const XpDictionaryRequest* request, XpDictionaryOpenStorage* storage,
                               XpDictionaryOpen* out) {
  struct Context {
    Dictionary& dictionary;
    const char* folder;
    std::string resolved;
    DictionaryRegistry::Context registry;
    HalFile ifo;
  };
  static_assert(sizeof(Context) <= sizeof(*storage) && alignof(Context) <= alignof(XpDictionaryOpenStorage));
  auto& dict = *static_cast<Dictionary*>(request->dictionary);
  ::new (storage) Context{dict, reinterpret_cast<const char*>(request->text.data), {}, {}, {}};
  auto* context = std::launder(reinterpret_cast<Context*>(storage));
  context->registry.resolved = &context->resolved;
  dict.basePath.clear();
  *out = {context,
          DictionaryRegistry::services(context->registry),
          &dict.hasPlainDict,
          &dict.hasSyn,
          &dict.htmlDefinitions,
          &dict.inlineTypes,
          [](void* ctx, uint8_t kind) {
            static constexpr const char* suffixes[] = {".idx", ".dict", ".dict.dz", ".syn"};
            static_assert(XP_DICTIONARY_EXISTS_INDEX == 0 && XP_DICTIONARY_EXISTS_PLAIN == 1 &&
                          XP_DICTIONARY_EXISTS_COMPRESSED == 2 && XP_DICTIONARY_EXISTS_SYNONYMS == 3);
            static_assert(sizeof(suffixes) / sizeof(suffixes[0]) == XP_DICTIONARY_EXISTS_SYNONYMS + 1);
            return Storage.exists((static_cast<Context*>(ctx)->resolved + suffixes[kind]).c_str());
          },
          [](void* ctx, XpDictionaryFile* file) {
            auto& c = *static_cast<Context*>(ctx);
            if (!Storage.openFileForRead("DICT", c.resolved + ".ifo", c.ifo)) return false;
            *file = dictionaryFile(c.ifo);
            return true;
          },
          [](void* ctx) { static_cast<Context*>(ctx)->ifo = HalFile{}; },
          [](void* ctx) { return static_cast<Context*>(ctx)->resolved.size(); },
          [](void* ctx) {
            auto& c = *static_cast<Context*>(ctx);
            c.dictionary.entryList = makeUniqueNoThrow<DictEntryList>();
            return c.dictionary.entryList != nullptr;
          },
          [](void* ctx) {
            auto& c = *static_cast<Context*>(ctx);
            c.dictionary.basePath = std::move(c.resolved);
          },
          [](void* ctx, uint8_t event, size_t n) {
            const auto& c = *static_cast<Context*>(ctx);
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
                        static_cast<unsigned>(PATH_BUF_BYTES - LONGEST_SUFFIX_LEN - 1));
                break;
              case DictionaryOpenEvent::Allocation:
                LOG_ERR("DICT", "Out of memory for the %u byte entry list",
                        static_cast<unsigned>(sizeof(DictEntryList)));
                break;
            }
          },
          [](void* ctx) { std::destroy_at(static_cast<Context*>(ctx)); }};
}

bool Dictionary::buildPath(char* buf, size_t bufSize, const char* suffix) const {
  const int n = snprintf(buf, bufSize, "%s%s", basePath.c_str(), suffix);
  if (n < 0 || static_cast<size_t>(n) >= bufSize) {
    LOG_ERR("DICT", "Path too long: %s%s", basePath.c_str(), suffix);
    return false;
  }
  return true;
}

void Dictionary::indexResources(void* dictionary, bool syn, XpDictionaryIndexStorage* storage, XpDictionaryIndex* out) {
  struct Context {
    std::string sourcePath, sidecarPath;
    HalFile source;
    std::unique_ptr<uint8_t[]> buffer;
    HalFile sidecar;
    unsigned long startMs;
  };
  static_assert(sizeof(Context) <= sizeof(*storage) && alignof(Context) <= alignof(XpDictionaryIndexStorage));
  const auto& base = static_cast<Dictionary*>(dictionary)->basePath;
  ::new (storage) Context{base + (syn ? ".syn" : ".idx"), base + (syn ? ".sidx" : ".qidx"), {}, {}, {}, 0};
  auto* c = std::launder(reinterpret_cast<Context*>(storage));
  *out = {c,
          dictionaryFile(c->source),
          dictionaryFile(c->sidecar),
          [](void* ctx) {
            auto& c = *static_cast<Context*>(ctx);
            return Storage.openFileForRead("DICT", c.sourcePath, c.source);
          },
          [](void* ctx) {
            auto& c = *static_cast<Context*>(ctx);
            return Storage.openFileForRead("DICT", c.sidecarPath, c.sidecar);
          },
          [](void* ctx, uint8_t** buffer, size_t* length) -> uint8_t {
            auto& c = *static_cast<Context*>(ctx);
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
          },
          [](void* ctx, uint8_t status, const XpDictionaryScan* scan) {
            auto& c = *static_cast<Context*>(ctx);
            if (status == XP_DICTIONARY_SCAN_OK) {
              LOG_INF("DICT", "Indexed %lu entries (%lu samples) from %s in %lu ms",
                      static_cast<unsigned long>(scan->entryCount), static_cast<unsigned long>(scan->sampleCount),
                      c.sourcePath.c_str(), millis() - c.startMs);
              return;
            }
            if (status == XP_DICTIONARY_SCAN_READ_ERROR)
              LOG_ERR("DICT", "Index scan read failed at %lu", static_cast<unsigned long>(scan->position));
            LOG_ERR("DICT", "Index build failed, removing %s", c.sidecarPath.c_str());
            c.sidecar.close();
            Storage.remove(c.sidecarPath.c_str());
          },
          [](void* ctx) { std::destroy_at(static_cast<Context*>(ctx)); }};
}

bool Dictionary::readDefinition(const DictLocation& location, DictionaryBuffer& out, LookupResult* outResult,
                                bool append, bool* exceedsLimit) {
  XpDictionaryDataStorage storage;
  XpDictionaryDefinition io;
  definitionResources(this, &out, {location.offset, location.size, location.found, location.readError}, append,
                      &storage, &io);
  const uint8_t result = xp_dictionary_definition(&io);
  io.drop(io.context);
  const bool capped = result == XP_DICTIONARY_LOOKUP_ENTRY_CAP;
  if (exceedsLimit) *exceedsLimit = capped;
  if (result != XP_DICTIONARY_LOOKUP_FOUND && outResult)
    *outResult = capped ? LookupResult::ReadError : static_cast<LookupResult>(result);
  return result == XP_DICTIONARY_LOOKUP_FOUND;
}

void Dictionary::definitionResources(void* dictionary, void* output, XpDictionaryLocation location, bool append,
                                     XpDictionaryDataStorage* storage, XpDictionaryDefinition* descriptor) {
  struct Context {
    Dictionary& dictionary;
    DictionaryBuffer& out;
    HalFile data, tmp;
    char path[PATH_BUF_BYTES]{};
    DictionaryBuffer decoded;
  };
  static_assert(sizeof(Context) <= sizeof(*storage) && alignof(Context) <= alignof(XpDictionaryDataStorage));
  auto& dict = *static_cast<Dictionary*>(dictionary);
  auto& out = *static_cast<DictionaryBuffer*>(output);
  ::new (storage) Context{dict, out, {}, {}, {}, {}};
  auto* context = std::launder(reinterpret_cast<Context*>(storage));
  *descriptor = {context,
                 dictionaryFile(context->data),
                 location.offset,
                 location.size,
                 location.found,
                 dict.hasPlainDict,
                 dict.htmlDefinitions,
                 append,
                 dict.inlineTypes,
                 out.size(),
                 out.capacity(),
                 []() -> size_t { return ESP.getMaxAllocHeap(); },
                 [](void* ctx, uint8_t kind) {
                   auto& c = *static_cast<Context*>(ctx);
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
                 },
                 [](void* ctx, XpDictionaryZip* zip) {
                   auto& c = *static_cast<Context*>(ctx);
                   return DictZip::openInput(c.path, c.data, c.tmp, zip);
                 },
                 [](void* ctx) {
                   auto& c = *static_cast<Context*>(ctx);
                   c.data = HalFile{};
                   c.tmp = HalFile{};
                 },
                 [](void* ctx, size_t size, bool assign) -> uint8_t* {
                   auto& out = static_cast<Context*>(ctx)->out;
                   if (assign) out.resize(0);
                   return reinterpret_cast<uint8_t*>(out.resize(size));
                 },
                 [](void* ctx, size_t length) -> uint8_t* {
                   auto& decoded = static_cast<Context*>(ctx)->decoded;
                   return reinterpret_cast<uint8_t*>(decoded.resize(length));
                 },
                 [](void* ctx) {
                   auto& c = *static_cast<Context*>(ctx);
                   c.out = std::move(c.decoded);
                 },
                 [](void* ctx, uint8_t event, uint32_t a, uint32_t b, uint32_t c) {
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
                               static_cast<Context*>(ctx)->dictionary.basePath.c_str(), static_cast<int>(a));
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
                 },
                 [](void* ctx) { return static_cast<Context*>(ctx)->out.size(); },
                 [](void* ctx) { std::destroy_at(static_cast<Context*>(ctx)); }};
}

void Dictionary::lookupResources(const XpDictionaryRequest* request, XpDictionarySearchStorage* storage,
                                 XpDictionaryLookup* out) {
  struct Context {
    Dictionary& dictionary;
    const char* word;
    DictionaryBuffer& definition;
    std::string& matched;
    std::string cleaned;
    std::vector<std::string> variants;
    HalFile files[4];
    const char* headword;
    XpDictionaryLocation location;
  };
  static_assert(sizeof(Context) <= sizeof(*storage) && alignof(Context) <= alignof(XpDictionarySearchStorage));
  auto& dict = *static_cast<Dictionary*>(request->dictionary);
  ::new (storage) Context{dict,
                          reinterpret_cast<const char*>(request->text.data),
                          *static_cast<DictionaryBuffer*>(request->output),
                          *static_cast<std::string*>(request->matched),
                          {},
                          {},
                          {},
                          nullptr,
                          {}};
  auto* context = std::launder(reinterpret_cast<Context*>(storage));
  const auto heap = HalMemory::getDefaultHeap();
  *out = {context,
          request->text.length + 1,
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
           dictionaryFile(context->files[3])},
          [](void* ctx, uint8_t slot) {
            auto& c = *static_cast<Context*>(ctx);
            static constexpr const char* suffixes[] = {".idx", ".qidx", ".syn", ".sidx"};
            static_assert(XP_DICTIONARY_SESSION_INDEX == 0 && XP_DICTIONARY_SESSION_SAMPLES == 1 &&
                          XP_DICTIONARY_SESSION_SYNONYMS == 2 && XP_DICTIONARY_SESSION_SYNONYM_SAMPLES == 3);
            static_assert(sizeof(suffixes) / sizeof(suffixes[0]) == XP_DICTIONARY_SESSION_SYNONYM_SAMPLES + 1);
            static_assert(sizeof(c.files) / sizeof(c.files[0]) == sizeof(suffixes) / sizeof(suffixes[0]));
            char path[PATH_BUF_BYTES];
            return c.dictionary.buildPath(path, sizeof(path), suffixes[slot]) &&
                   Storage.openFileForRead("DICT", path, c.files[slot]);
          },
          [](void* ctx, uint8_t slot) { static_cast<Context*>(ctx)->files[slot].close(); },
          [](void* ctx) {
            LOG_ERR("DICT", "Synonym index unusable for %s; synonyms skipped",
                    static_cast<Context*>(ctx)->dictionary.basePath.c_str());
          },
          [](void*, bool synonym, uint32_t at) {
            if (synonym)
              LOG_ERR("DICT", "Synonym seek to %lu failed", static_cast<unsigned long>(at));
            else
              LOG_ERR("DICT", "Index seek to %lu failed", static_cast<unsigned long>(at));
          },
          [](void* ctx, const uint8_t* word, XpDictionaryLocation location, XpDictionaryAppend* append) {
            auto& c = *static_cast<Context*>(ctx);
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
                       heap.largestBlockBytes,
                       [](void* ctx, size_t index) -> XpDictionaryLocation {
                         const auto& l = static_cast<Context*>(ctx)->dictionary.entryList->entries_[index].location;
                         return {l.offset, l.size, l.found, l.readError};
                       },
                       [](void* ctx, size_t bytes) {
                         auto& list = *static_cast<Context*>(ctx)->dictionary.entryList;
                         auto buffer = makeUniqueNoThrow<char[]>(bytes);
                         if (!buffer) return false;
                         auto& entry = list.entries_[list.count_];
                         entry.headword = std::move(buffer);
                         entry.headwordCapacity = bytes;
                         return true;
                       },
                       [](void* ctx) {
                         auto& c = *static_cast<Context*>(ctx);
                         auto& entry = c.dictionary.entryList->entries_[c.dictionary.entryList->count_++];
                         memcpy(entry.headword.get(), c.headword, strlen(c.headword) + 1);
                         entry.location = {c.location.offset, c.location.size, c.location.found, c.location.readError};
                       }};
          },
          [](void* ctx, uint8_t status, size_t bytes) {
            auto& list = *static_cast<Context*>(ctx)->dictionary.entryList;
            if (status == XP_DICTIONARY_APPEND_FULL)
              LOG_ERR("DICT", "Entry list full at %u entries", static_cast<unsigned>(list.size()));
            else
              LOG_ERR("DICT", "Low heap for %u byte headword", static_cast<unsigned>(bytes));
          },
          [](void* ctx) {
            auto& c = *static_cast<Context*>(ctx);
            c.cleaned = std::string(c.word ? c.word : "");
            return reinterpret_cast<uint8_t*>(c.cleaned.data());
          },
          [](void* ctx, size_t start, size_t end) {
            auto& s = static_cast<Context*>(ctx)->cleaned;
            s.resize(end);
            s.erase(0, start);
          },
          [](void* ctx) { static_cast<Context*>(ctx)->variants.reserve(6); },
          [](void* ctx, size_t length, uint8_t suffix) {
            auto& c = *static_cast<Context*>(ctx);
            auto variant = c.cleaned.substr(0, length);
            if (suffix) variant.push_back(static_cast<char>(suffix));
            if (std::find(c.variants.begin(), c.variants.end(), variant) == c.variants.end())
              c.variants.push_back(std::move(variant));
          },
          [](void* ctx, uint8_t kind, size_t index) -> XpDictionaryView {
            const auto& c = *static_cast<Context*>(ctx);
            if (static_cast<DictionaryView>(kind) == DictionaryView::Headword) {
              const char* head = c.dictionary.entryList->at(index).headword.get();
              return {reinterpret_cast<const uint8_t*>(head), strlen(head)};
            }
            if (static_cast<DictionaryView>(kind) == DictionaryView::Variant && index >= c.variants.size())
              return {nullptr, 0};
            const auto& text =
                static_cast<DictionaryView>(kind) == DictionaryView::Cleaned ? c.cleaned : c.variants[index];
            return {reinterpret_cast<const uint8_t*>(text.data()), text.size()};
          },
          [](void* ctx) {
            auto& c = *static_cast<Context*>(ctx);
            std::vector<std::string>{}.swap(c.variants);
            for (size_t i = 4; i; --i) c.files[i - 1] = HalFile{};
          },
          [](void* ctx, bool synonym) {
            auto& c = *static_cast<Context*>(ctx);
            const char* title = synonym ? c.cleaned.c_str() : c.dictionary.entryList->front().headword.get();
            c.matched = title;
          },
          [](void* ctx, size_t index) -> XpDictionaryLocation {
            const auto& location = static_cast<Context*>(ctx)->dictionary.entryList->at(index).location;
            return {location.offset, location.size, location.found, location.readError};
          },
          [](void* ctx, uint8_t operation, const uint8_t* data, size_t size) {
            auto& out = static_cast<Context*>(ctx)->definition;
            switch (static_cast<DictionaryOutput>(operation)) {
              case DictionaryOutput::Reserve:
                out.resize(0);
                out.reserve(size);
                break;
              case DictionaryOutput::Append:
                out.append(reinterpret_cast<const char*>(data), size);
                break;
              case DictionaryOutput::Capacity:
                break;
              case DictionaryOutput::Grow:
                out.reserve(size);
                break;
              case DictionaryOutput::Restore:
                out.resize(size);
                break;
            }
            return out.capacity();
          },
          []() -> size_t { return ESP.getMaxAllocHeap(); },
          [](void*, uint8_t event, uint32_t a, uint32_t b) {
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
                        static_cast<unsigned long>(MAX_DEFINITION_BYTES), static_cast<unsigned>(a),
                        static_cast<unsigned>(b));
                break;
              case DictionaryLookupEvent::LowHeap:
                LOG_ERR("DICT", "Low heap for combined %lu byte definition", static_cast<unsigned long>(a));
                break;
            }
          },
          [](void* ctx) { std::destroy_at(static_cast<Context*>(ctx)); }};
}
