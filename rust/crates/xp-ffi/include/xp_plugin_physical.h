#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include "xp_plugin.h"

#ifdef __cplusplus
extern "C" {
#endif
// Caller storage for one catalog request: the native request strings and
// the pluginhttp exchange that borrows them.
#define XP_PLUGIN_REQUEST_WORDS 188
#define XP_PLUGIN_README_WORDS 40
typedef union {
  uint64_t alignment;
  unsigned char bytes[XP_PLUGIN_REQUEST_WORDS * sizeof(void*)];
} XpPluginRequestStorage;
// Caller storage for a README handed to the definition viewer.
typedef union {
  uint64_t alignment;
  unsigned char bytes[XP_PLUGIN_README_WORDS * sizeof(void*)];
} XpPluginReadmeStorage;
typedef struct {
  XpPluginSpan key;
  XpPluginSpan value;
} XpPluginHeader;
// Named native storage and radio leaves for the Rust plugin catalog and
// Plugin Hub owners (app/catalog/plugins). Each leaf is one HalStorage or
// WiFi call with the same arguments as the native activities used. Paths
// are NUL-terminated. No leaf calls into Rust; the owner calls the Rust
// settings writer, plugin event emitter, library marker and file reader.
typedef struct {
  bool (*exists)(const char* path);
  bool (*mkdir)(const char* path);
  bool (*remove)(const char* path);
  // Storage.rmdir: removes an empty directory only.
  bool (*rmdir)(const char* path);
  // Storage.writeFile with the given bytes (atomic temporary and replace).
  bool (*write)(const char* path, const uint8_t* bytes, size_t length);
  // Storage.replaceFile(from, to).
  bool (*replace)(const char* from, const char* to);
  // WiFi.disconnect(true) then WiFi.mode(WIFI_OFF).
  void (*radio_off)(void);
  // A HalFile on the heap: Storage.openFileForRead("PCAT", path) when read
  // is set, else Storage.open(path). Null when it fails or on OOM.
  void* (*open)(const char* path, bool read);
  bool (*is_directory)(void* file);
  size_t (*size)(void* file);
  int32_t (*read)(void* file, uint8_t* buffer, size_t length);
  // openNextFile and getName into name. False at the end.
  bool (*next)(void* directory, char* name, size_t capacity, bool* is_directory);
  void (*close)(void* file);
  // Storage.removeDir: removes the directory and everything in it.
  bool (*remove_dir)(const char* path);
  // SETTINGS.pluginsEnabled and SETTINGS.pluginHubPromptHidden.
  bool (*plugins_enabled)(void);
  bool (*hub_hidden)(void);
  // &SETTINGS.pluginHubPromptHidden. The Rust owner sets it and saves the
  // settings with the Rust settings writer.
  uint8_t* (*hub_prompt)(void);
  // MD5Builder hex digest of the bytes, 32 characters and a NUL.
  void (*md5)(const uint8_t* bytes, size_t length, char out[33]);
  // library::dirtyServices: returns the const XpLibraryIo* loan built in
  // storage (dirty non-null), or ends the loan (dirty null).
  const void* (*library)(void* storage, uint8_t** dirty);
  // pluginevents::eventCodec and pluginevents::eventAppend, as the reader
  // event ports lend them.
  XpPluginSequence* (*event_codec)(XpPluginEventStorage* storage, XpPluginEmitOps* ops);
  void (*event_append)(XpPluginAppendStorage* storage, void* event, const XpPluginSubscriber* sub, XpPluginOps* ops);
  // The plugin event subscription table that pluginevents reads.
  const XpPluginSubscriber* (*subscribers)(void);
  // A SecureHttpClient session; setReuse(true) when reuse is set. Null on OOM.
  void* (*session)(bool reuse);
  void (*close_session)(void* session);
  // pluginhttp::prepareRequest with copies of the request in storage. A
  // null dest collects the body in DRAM. False when the request is refused.
  bool (*request)(XpPluginRequestStorage* storage, void* session, XpPluginSpan url, XpPluginSpan method,
                  XpPluginSpan body, const XpPluginHeader* headers, size_t count, size_t limit, const char* dest,
                  XpPluginTransport* transport);
  void (*release)(XpPluginRequestStorage* storage);
  // HalStorage::readFileToString("PCAT", path) split at its Rust call: build
  // the const XpHalReadServices* for xp_hal_read_string in storage, with a
  // copy of the title. The path is borrowed until readme_done.
  const void* (*readme)(XpPluginReadmeStorage* storage, const char* path, XpPluginSpan title);
  // Logs as readFileToString and the native README path did for a result
  // other than 1, then returns null. For 1, returns the
  // XpDefinitionNativeTransfer that moves the text.
  void* (*readme_done)(XpPluginReadmeStorage* storage, uint32_t result);
  void (*release_readme)(XpPluginReadmeStorage* storage);
  // firmwareidentity::FAMILY, CROSSPOINT_VERSION, PLUGIN_CAPABILITIES and
  // PLUGIN_API_VERSION, as the catalog templates expand them.
  const char* family;
  const char* version;
  const char* capabilities;
  int32_t api;
} XpPluginPhysical;
extern const XpPluginPhysical XP_PLUGIN_PHYSICAL;
#ifdef __cplusplus
}
#endif
