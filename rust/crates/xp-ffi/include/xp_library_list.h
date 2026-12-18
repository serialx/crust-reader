#pragma once
#include "xp_ffi.h"

#ifdef __cplusplus
extern "C" {
#endif

// The Rust visit owns the file and strings. The legacy list ABI below is
// for host oracles only. Settings still calls xp_library_rebuild on device.
typedef struct {
  uint32_t header[16];
  void* file;
  bool failed;
} XpLibraryList;
typedef struct {
  bool (*open)(void*);
  uint32_t (*size)(const uint8_t*);
  uint8_t* (*resize)(void*, size_t);  // Host oracle only.
  void (*sleep_image_changed)(const char*);
  void (*cache_error)(const uint8_t*);
  void (*finish_delete)(void* cache, const uint8_t* failed_path);
  void (*lookup_oom)(void);
} XpLibraryStorage;
extern const XpLibraryStorage XP_LIBRARY_STORAGE;

// Only entry prunes recents and checks dirty and metadata. Reopen after a
// child, rebuild or during replay always reads the installed file directly.
bool xp_library_list_open(XpLibraryList*, void* file, bool entry, bool metadata, uint8_t* rejection);
bool xp_library_rebuild(XpLibraryStats*, bool metadata);
bool xp_library_list_pins(XpLibraryList*, uint16_t* rows, uint8_t* count);

enum { XP_LIST_DISPLAY, XP_LIST_REPLAY, XP_LIST_PATH, XP_LIST_INITIAL };
// Display uses native strings (optional name), replay uses three 256-byte
// buffers, path writes the first string, initial has no output buffers.
uint32_t xp_library_list_row(XpLibraryList*, uint8_t sort, uint16_t row, uint8_t operation, void* title, void* author,
                             void* name);
// Query is folded in place. Matches holds bookCount rows. Author scratch is
// a string for normal reads or a 256-byte buffer for strict replay.
int32_t xp_library_list_filter(XpLibraryList*, uint8_t sort, uint8_t* query, size_t length, uint16_t* matches,
                               void* author, bool replay);
// Both paths have trailing NULs outside the span. A null owner means
// Recent only. Otherwise finish_delete releases the cache string storage
// before the Recent save, even when removing the source failed.
bool xp_library_list_remove(XpStoreBytes path, void* owner, XpStoreBytes cache);
#ifdef __cplusplus
}
#endif
