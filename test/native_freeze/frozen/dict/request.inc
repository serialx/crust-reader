typedef struct {
  void* context;
  // count <= entryCapacity; location accepts [0,count), finish inserts at count.
  // capacity is the current slot's headword capacity (zero when full); bytes includes its NUL.
  size_t count, entryCapacity, capacity, bytes, freeBytes, largestBlock;
  XpDictionaryLocation (*location)(void*, size_t);
  bool (*allocate)(void*, size_t);
  void (*finish)(void*);
} XpDictionaryAppend;
// Returns XP_DICTIONARY_APPEND_*. Full lists still accept duplicates without inserting.
uint8_t xp_dictionary_append(const XpDictionaryAppend*, uint32_t, uint32_t);

// Each operation constructs native HAL and container objects in caller-owned storage.
// Sizes are in pointer words, including the larger fake HAL objects on the host.
#if UINTPTR_MAX == UINT32_MAX
typedef struct {
  uintptr_t words[XP_DICTIONARY_OPEN_WORDS];
} XpDictionaryOpenStorage;
typedef struct {
  uintptr_t words[XP_DICTIONARY_INDEX_WORDS];
} XpDictionaryIndexStorage;
typedef struct {
  uintptr_t words[XP_DICTIONARY_SEARCH_WORDS];
} XpDictionarySearchStorage;
typedef struct {
  uintptr_t words[XP_DICTIONARY_DATA_WORDS];
} XpDictionaryDataStorage;
#else
typedef struct {
  uintptr_t words[XP_DICTIONARY_HOST_WORDS];
} XpDictionaryOpenStorage;
typedef struct {
  uintptr_t words[XP_DICTIONARY_HOST_WORDS];
} XpDictionaryIndexStorage;
typedef struct {
  uintptr_t words[XP_DICTIONARY_HOST_WORDS];
} XpDictionarySearchStorage;
typedef struct {
  uintptr_t words[XP_DICTIONARY_HOST_WORDS];
} XpDictionaryDataStorage;
#endif
typedef struct {
  const uint8_t* data;
  size_t length;
} XpDictionaryView;
typedef struct {
  void* context;
  XpDictionaryRegistry registry;
  bool *plain, *syn, *html, *inlineTypes;
  bool (*exists)(void*, uint8_t);
  bool (*ifo)(void*, XpDictionaryFile*);
  void (*closeIfo)(void*);
  size_t (*length)(void*);
  bool (*allocate)(void*);
  void (*finish)(void*);
  void (*diagnostic)(void*, uint8_t, size_t);
  void (*drop)(void*);
} XpDictionaryOpen;
typedef struct {
  void* context;
  XpDictionaryFile source, sidecar;
  bool (*openSource)(void*);
  bool (*openSidecar)(void*);
  uint8_t (*start)(void*, uint8_t**, size_t*);
  void (*finish)(void*, uint8_t, const XpDictionaryScan*);
  void (*drop)(void*);
} XpDictionaryIndex;
typedef struct {
  XpDictionaryFile input, output;
  size_t (*heap)();
  uint8_t* (*allocate)(size_t);
  void (*release)(uint8_t*);
} XpDictionaryZip;
uint8_t xp_dictionary_extract(const XpDictionaryZip*, uint32_t, uint32_t);
typedef struct {
  void* context;
  XpDictionaryFile file;
  uint32_t offset, size;
  bool found, plain, html, append, inlineTypes;
  size_t length, capacity;
  size_t (*heap)();
  bool (*open)(void*, uint8_t);
  bool (*openZip)(void*, XpDictionaryZip*);
  void (*closeTmp)(void*);
  uint8_t* (*resize)(void*, size_t, bool);
  uint8_t* (*decoded)(void*, size_t);
  void (*commitDecoded)(void*);
  void (*diagnostic)(void*, uint8_t, uint32_t, uint32_t, uint32_t);
  size_t (*outputLength)(void*);
  void (*drop)(void*);
} XpDictionaryDefinition;
uint8_t xp_dictionary_definition(const XpDictionaryDefinition*);
typedef struct {
  void* context;
  size_t wordBytes, stringSize, freeBytes, largestBlock;
  bool open, entries, synonyms, html;
  size_t* count;
  uint8_t* word;
  XpDictionaryFile files[4];
  bool (*openFile)(void*, uint8_t);
  void (*closeFile)(void*, uint8_t);
  void (*synError)(void*);
  void (*seekError)(void*, bool, uint32_t);
  void (*prepareAppend)(void*, const uint8_t*, XpDictionaryLocation, XpDictionaryAppend*);
  void (*appendError)(void*, uint8_t, size_t);
  XpDictionaryView (*headword)(void*, size_t);
  void (*close)(void*);
  void (*title)(void*, XpDictionaryView);
  XpDictionaryLocation (*location)(void*, size_t);
  uint8_t* (*resize)(void*, size_t reserve, size_t length, size_t* capacity);
  size_t (*heap)();
  void (*diagnostic)(void*, uint8_t, uint32_t, uint32_t);
  void (*drop)(void*);
} XpDictionaryLookup;
typedef struct XpDictionaryRequest XpDictionaryRequest;
typedef struct {
  void (*open)(const XpDictionaryRequest*, XpDictionaryOpenStorage*, XpDictionaryOpen*);
  void (*index)(void*, bool, XpDictionaryIndexStorage*, XpDictionaryIndex*);
  void (*synError)(void*);
  void (*lookup)(const XpDictionaryRequest*, XpDictionarySearchStorage*, XpDictionaryLookup*);
  void (*definition)(void*, void*, XpDictionaryLocation, bool, XpDictionaryDataStorage*, XpDictionaryDefinition*);
} XpDictionaryOps;
// A synchronous loan of the dictionary and optional output objects. No service retains the request.
struct XpDictionaryRequest {
  const XpDictionaryOps* ops;
  void* dictionary;
  XpDictionaryView text;
  void *output, *matched;
  void (*yieldFn)(void*);
  void* yieldCtx;
  bool open, syn;
};
bool xp_dictionary_open(const XpDictionaryRequest*);
uint8_t xp_dictionary_index(const XpDictionaryRequest*, bool);
uint8_t xp_dictionary_lookup(const XpDictionaryRequest*);
