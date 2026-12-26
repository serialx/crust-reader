#pragma once

#include <HalStorage.h>
#include <xp_ffi.h>

#include <cstdint>
#include <memory>
#include <string>
#include <vector>

#include "DictionaryBuffer.h"

// Physical leaves with access to the native containers. Only Rust schedules the operations.
extern "C" {
void xp_dict_syn_error(void* ctx);
void xp_dict_open_init(void* dictionary, XpDictionaryView folder, XpDictionaryOpenStorage* storage,
                       XpDictionaryOpen* out);
bool xp_dict_open_allocate(void* ctx);
void xp_dict_open_finish(void* ctx);
void xp_dict_index_init(void* dictionary, bool syn, XpDictionaryIndexStorage* storage, XpDictionaryIndex* out);
void xp_dict_data_init(void* dictionary, void* output, XpDictionaryLocation location, bool append,
                       XpDictionaryDataStorage* storage, XpDictionaryDefinition* descriptor);
bool xp_dict_data_open(void* ctx, uint8_t kind);
void xp_dict_data_diagnostic(void* ctx, uint8_t event, uint32_t a, uint32_t b, uint32_t c);
void xp_dict_data_drop(void* ctx);
void xp_dict_search_init(const XpDictionaryQuery* query, XpDictionarySearchStorage* storage, XpDictionaryLookup* out);
bool xp_dict_search_open_file(void* ctx, uint8_t slot);
void xp_dict_search_syn_error(void* ctx);
bool xp_dict_entry_allocate(void* ctx, size_t bytes);
void xp_dict_entry_finish(void* ctx);
void xp_dict_search_prepare_append(void* ctx, const uint8_t* word, XpDictionaryLocation location,
                                   XpDictionaryAppend* append);
void xp_dict_search_append_error(void* ctx, uint8_t status, size_t bytes);
XpDictionaryView xp_dict_search_headword(void* ctx, size_t index);
XpDictionaryLocation xp_dict_location(void* ctx, size_t index);
}

// Result of an index search — file location of a definition without reading it.
struct DictLocation {
  uint32_t offset = 0;  // byte offset in .dict data
  uint32_t size = 0;    // byte length in .dict data
  bool found = false;
  // Set when the search was cut short by an .idx open or seek failure rather than
  // reaching a verdict, so a failed search isn't reported as a genuine miss.
  bool readError = false;
};

// One resolved entry of a word: the headword it is filed under and where its
// definition lives. A .idx may list the same headword more than once (one
// entry per part of speech) and a .syn can point at several entries, so one
// word can map to several of these.
struct DictEntry {
  std::unique_ptr<char[]> headword;
  size_t headwordCapacity = 0;
  DictLocation location;
};

// The entries one word maps to, in a list of fixed capacity.
//
// How many entries a word has is not known before the index is scanned, so the
// list is sized once for the worst case and reused: a lookup never grows a
// container on the heap. The capacity covers the largest group measured in a
// real dictionary (100 .syn records for one synonym, 14 .idx entries for one
// headword) with margin; a longer group is cut short and logged.
class DictEntryList {
 public:
  static constexpr size_t kMaxEntries = 128;

  size_t size() const { return count_; }
  const DictEntry& at(size_t index) const { return entries_[index]; }
  const DictEntry& front() const { return entries_[0]; }

  friend class Dictionary;
  friend void xp_dict_search_init(const XpDictionaryQuery* query, XpDictionarySearchStorage* storage,
                                  XpDictionaryLookup* out);
  friend bool xp_dict_entry_allocate(void* ctx, size_t bytes);
  friend void xp_dict_entry_finish(void* ctx);
  friend void xp_dict_search_prepare_append(void* ctx, const uint8_t* word, XpDictionaryLocation location,
                                            XpDictionaryAppend* append);

 private:
  DictEntry entries_[kMaxEntries];
  size_t count_ = 0;
  // Rust tracks allocation failure per search. Keep the old flag's space so
  // the allocation threshold and the size reported on failure stay identical.
  [[maybe_unused]] bool lowMemory_ = false;
};

// Marks the headword label line of a plain-text definition. The wrap loop
// draws a line that starts with it in bold.
inline constexpr char DICTIONARY_PLAIN_HEADWORD_MARKER = '\x01';

// Slim StarDict reader: exact-match lookup with a synonym and mini stemming
// fallback.
//
// Expects /dictionaries/<folder>/<stem>.idx (uncompressed) plus <stem>.dict or
// <stem>.dict.dz, and an optional <stem>.syn synonym index. Lookups
// binary-search a lazily built sampled-offset sidecar (<stem>.qidx, byte offset
// of every SAMPLE_INTERVAL-th .idx entry), then linear-scan at most
// SAMPLE_INTERVAL entries. A present .syn gets a parallel <stem>.sidx sidecar;
// its entries carry an ordinal (the N-th .idx entry) resolved back to a byte
// offset via the same fixed-interval .qidx samples. Everything streams from SD;
// no index is held in RAM.
class Dictionary {
 public:
  // Why a lookup did not return a definition — so the UI can tell a genuine
  // miss apart from a real failure, and name the failure.
  enum class LookupResult : uint8_t {
    Found,       // hit — definition filled
    NotFound,    // the word is genuinely not in the dictionary
    LowMemory,   // found, but an allocation failed: the ~32KB .dict.dz inflate
                 // window / chunk buffer, or the definition text buffer, couldn't
                 // be obtained from the fragmented heap. THIS is the "stopped
                 // finding words until restart" case — definitively memory.
    Decompress,  // found, but decompression genuinely failed (corrupt/truncated
                 // .dict.dz — a read/inflate error, not a memory shortage)
    ReadError,   // found, but a file open/bounds/IO error prevented reading it
  };

  // Resolve the dictionary folder and validate its files. Rejects
  // dictionaries with 64-bit index offsets (idxoffsetbits=64 in .ifo).
  bool open(const char* folderName);
  bool isOpen() const { return !basePath.empty(); }

  // True when the .qidx sidecar (or the .sidx sidecar of a present .syn) is
  // missing or stale — call buildIndex() first so the UI can show an
  // "Indexing…" message for the slow first pass.

  // Declared HTML/XDXF and decoded inline fields use the EPUB rendering pipeline.
  bool definitionsAreHtml() const { return htmlDefinitions; }

  bool needsIndex();

  // Why an index build failed — the scan buffer is a heap allocation, so the
  // same fragmentation that breaks lookups can break indexing, and it deserves
  // the same "Not enough memory" rather than a generic error.
  enum class IndexResult : uint8_t {
    Ok,
    LowMemory,  // the scan buffer couldn't be allocated
    ReadError,  // source open/read or sidecar write failure
  };

  // One streaming pass over .idx writing the .qidx sidecar, plus a pass over
  // .syn writing the .sidx sidecar when a synonym file is present. Each sidecar
  // is rebuilt only when actually stale. yieldFn (optional) is called every
  // ~64KB consumed to feed the watchdog / repaint the UI. *outResult (if
  // provided) reports why a failed build failed; only the mandatory .idx pass
  // can fail the build (a failed .syn pass just disables synonyms).
  bool buildIndex(void (*yieldFn)(void*) = nullptr, void* ctx = nullptr, IndexResult* outResult = nullptr);

  // Clean the word, look it up, and on a miss retry dictionary-authored
  // synonyms then mini stem variants (-'s/-s/-es/-ies/-ed/-ing). When several
  // .syn records resolve to distinct headwords, their definitions are combined
  // in dictionary order and capped at MAX_DEFINITION_BYTES. Each headword is
  // labelled: <h2> in the HTML path, DICTIONARY_PLAIN_HEADWORD_MARKER in the
  // plain-text path, which draws the marked line in bold. Returns true on a
  // hit. *outResult (if provided) reports the precise outcome so the UI can
  // distinguish a genuine miss from a decompression / low-memory / read failure.
  bool lookup(const char* word, DictionaryBuffer& definitionOut, std::string& matchedHeadwordOut,
              LookupResult* outResult = nullptr);

  bool readDefinition(const DictLocation& location, DictionaryBuffer& out, LookupResult* outResult = nullptr,
                      bool append = false, bool* exceedsLimit = nullptr);
  XpDictionaryQuery query(const char* text, DictionaryBuffer* output, std::string* matched);
  XpDictionaryState state() { return {this, isOpen(), hasSyn}; }
  static constexpr uint32_t MAX_DEFINITION_BYTES = 64 * 1024;

 private:
  static_assert(MAX_DEFINITION_BYTES == XP_DICTIONARY_MAX_DEFINITION_BYTES);
  bool buildPath(char* buf, size_t bufSize, const char* suffix) const;
  friend void xp_dict_syn_error(void* ctx);
  friend void xp_dict_open_init(void* dictionary, XpDictionaryView folder, XpDictionaryOpenStorage* storage,
                                XpDictionaryOpen* out);
  friend bool xp_dict_open_allocate(void* ctx);
  friend void xp_dict_open_finish(void* ctx);
  friend void xp_dict_index_init(void* dictionary, bool syn, XpDictionaryIndexStorage* storage, XpDictionaryIndex* out);
  friend void xp_dict_data_init(void* dictionary, void* output, XpDictionaryLocation location, bool append,
                                XpDictionaryDataStorage* storage, XpDictionaryDefinition* descriptor);
  friend bool xp_dict_data_open(void* ctx, uint8_t kind);
  friend void xp_dict_data_diagnostic(void* ctx, uint8_t event, uint32_t a, uint32_t b, uint32_t c);
  friend void xp_dict_search_init(const XpDictionaryQuery* query, XpDictionarySearchStorage* storage,
                                  XpDictionaryLookup* out);
  friend bool xp_dict_search_open_file(void* ctx, uint8_t slot);
  friend void xp_dict_search_syn_error(void* ctx);
  friend bool xp_dict_entry_allocate(void* ctx, size_t bytes);
  friend void xp_dict_entry_finish(void* ctx);
  friend void xp_dict_search_prepare_append(void* ctx, const uint8_t* word, XpDictionaryLocation location,
                                            XpDictionaryAppend* append);
  friend void xp_dict_search_append_error(void* ctx, uint8_t status, size_t bytes);
  friend XpDictionaryView xp_dict_search_headword(void* ctx, size_t index);
  friend XpDictionaryLocation xp_dict_location(void* ctx, size_t index);
  std::string basePath;  // "/dictionaries/<folder>/<stem>", empty when not open
  bool hasPlainDict = false;
  bool hasSyn = false;  // a <stem>.syn synonym index exists next to the .idx
  bool htmlDefinitions = false;
  bool inlineTypes = false;

  // The entry list of the current lookup. Allocated once when the dictionary
  // opens and reused by every lookup, so a lookup never allocates a container.
  std::unique_ptr<DictEntryList> entryList;

  // Shared scan buffer: lookups are single-threaded and this avoids a
  // 256-byte array on the stack of every locate() call.
  char wordBuf[XP_DICTIONARY_WORD_BYTES] = {};
};
