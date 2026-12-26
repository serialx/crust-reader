#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#include "xp_ffi.h"
#include "xp_http_transfer.h"
#include "xp_json.h"
#ifdef __cplusplus
extern "C" {
#endif
enum {
#define XP_PLUGIN_EVENT(name, id, wire)
#define XP_PLUGIN_LIMIT(name, value) XP_PLUGIN_##name = value,
#include "xp_plugin_contract.def"
#undef XP_PLUGIN_LIMIT
#undef XP_PLUGIN_EVENT
};
typedef enum {
  XP_PLUGIN_SUB_FULL,
  XP_PLUGIN_SUB_LONG,
  XP_PLUGIN_SUB_UNKNOWN,
  XP_PLUGIN_SUB_ADDED,
  XP_PLUGIN_SUB_INVALID_META
} XpPluginSubscriptionDiagnostic;
// Calls are synchronous: ctx/vtables and input spans live until return. Callbacks
// must not retain borrowed pointers or reenter with active mutable contexts.
// Nested calls require independent contexts/JSON slots and valid outer borrows.
// Span data may be null only when len == 0. Null means absent where specified;
// a non-null zero-length span is an empty value, not absent. No NUL is implied.
// Callback inputs must be copied before return; encode/emit may pass stack data.
typedef struct {
  const uint8_t* data;
  size_t len;
} XpPluginSpan;
// view borrows the current string until replace; replace consumes both spans.
typedef struct {
  void* ctx;
  XpPluginSpan (*view)(const void*);
  void (*replace)(void*, size_t, size_t, XpPluginSpan);
} XpPluginString;
extern const char* const xp_plugin_roots[3];
bool xp_plugin_root(XpPluginSpan);
bool xp_plugin_reuse_dir(XpPluginSpan, XpPluginSpan);
bool xp_plugin_newer(XpPluginSpan, XpPluginSpan);
uint32_t xp_plugin_classify(bool browse, bool events);
uint32_t xp_plugin_picker(uint32_t kind, bool readme);
bool xp_plugin_discoverable(bool quarantined, bool js, bool device, bool manifest);
int32_t xp_plugin_subtitle(int32_t viewport, int32_t label_lines, int32_t label_height, int32_t value_height,
                           int32_t subtitle_height, int32_t padding);
void xp_plugin_substitute(const XpPluginString*, XpPluginSpan key, XpPluginSpan value, bool self_value);
void xp_plugin_encode(XpPluginSpan, void*, void (*append)(void*, XpPluginSpan));
bool xp_plugin_relative(XpPluginSpan);
int32_t xp_plugin_event(XpPluginSpan);
const char* xp_plugin_event_name(uint32_t);
uint8_t xp_plugin_event_mask(uint32_t);
// send borrows receive for the synchronous SDK chunk callback and closes
// any file before returning. close releases the client before radio restore.
// For minting, the caller retains the response backing the returned view.
typedef struct {
  XpPluginSpan body;
  int32_t status;
  bool failed, complete;
} XpPluginResponse;
typedef bool (*XpPluginReceive)(size_t size, size_t len, size_t max, size_t* reserved);
typedef bool (*XpPluginSend)(void*, XpPluginReceive, XpPluginResponse*);
typedef void (*XpPluginClose)(void*, const XpPluginResponse* failure);
int32_t xp_plugin_exchange(const XpHttpLeaves*, void*, XpPluginSend, XpPluginClose, XpPluginSpan token_path,
                           XpJsonView* token);
typedef struct {
  char name[XP_PLUGIN_SUB_NAME_BYTES];
  char dir[XP_PLUGIN_SUB_DIR_BYTES];
  uint8_t mask;
  uint8_t connect_mask;
  uint32_t meta_key_hash[XP_PLUGIN_EVENT_COUNT];
} XpPluginSubscriber;
// name/dir remain valid through the subscription iteration, including release.
// read lends the manifest through release. Diagnostics copy the event name synchronously.
typedef struct {
  void* ctx;
  size_t (*count)(void*);
  bool (*device)(void*, size_t);
  XpPluginSpan (*name)(void*, size_t);
  XpPluginSpan (*dir)(void*, size_t);
  XpPluginSpan (*read)(void*, size_t);
  void (*release)(void*);
  void (*diagnostic)(void*, uint32_t, size_t, size_t, XpPluginSpan);
} XpPluginSubscriptionOps;
void xp_plugin_subscriptions(XpPluginSubscriber table[XP_PLUGIN_MAX_EVENT_PLUGINS], const XpPluginSubscriptionOps*);
bool xp_plugin_any(const XpPluginSubscriber table[XP_PLUGIN_MAX_EVENT_PLUGINS], uint32_t event);
uint8_t xp_plugin_mask(const XpPluginSubscriber table[XP_PLUGIN_MAX_EVENT_PLUGINS], XpPluginSpan name);
typedef struct {
  void* ctx;
  XpPluginSpan (*read)(void*, const XpPluginSubscriber*);
} XpPluginConnectOps;
bool xp_plugin_wants_connect(const XpPluginSubscriber table[XP_PLUGIN_MAX_EVENT_PLUGINS], const XpPluginConnectOps*);
// Each entry point selects its operation family below. Unless documented,
// argument is zero and result is ignored. Boolean results are zero/nonzero.
// File sizes, counts and offsets use all 64 bits; HTTP results carry signed
// int32_t status in the low 32 bits (including negative transport errors).
typedef struct {
  void* ctx;
  uint64_t (*call)(void*, uint32_t operation, uint64_t argument);
} XpPluginOps;
// OPEN -> bool; SIZE -> bytes; WRITE -> written bytes of the caller's line;
// TRUNCATE(argument = previous size) rolls back a short write. Other results
// are ignored. OPEN precedes access; cap reset is CLOSE/REMOVE/OPEN; the caller
// owns final close. OPEN_ERROR/CAP/SHORT are diagnostic notifications only.
typedef enum {
  XP_PLUGIN_FILE_OPEN,
  XP_PLUGIN_FILE_CLOSE,
  XP_PLUGIN_FILE_REMOVE,
  XP_PLUGIN_FILE_SIZE,
  XP_PLUGIN_FILE_WRITE,
  XP_PLUGIN_FILE_TRUNCATE,
  XP_PLUGIN_FILE_FLUSH,
  XP_PLUGIN_FILE_OPEN_ERROR,
  XP_PLUGIN_FILE_CAP,
  XP_PLUGIN_FILE_SHORT
} XpPluginAppendOp;
void xp_plugin_append(const XpPluginOps*, size_t line_size);
// file, buffer and output point to separate native strings. Scratch and
// successful reads use buffer until release. append copies each token fragment.
typedef struct {
  XpPluginSpan (*view)(const void*);
  uint8_t* (*scratch)(void* buffer, size_t);
  void (*release)(void* buffer);
  void (*denied)(const void* file);
  void (*append)(void* output, const uint8_t*, size_t);
  void (*number)(void* output, int64_t);
  size_t (*write)(const void* file, XpPluginSpan);
} XpPluginFiles;
typedef struct {
  const XpPluginFiles* files;
  void* buffer;
  const void* token_file;
  XpPluginSpan token_path;
  const void* config_file;
  void* token;
} XpPluginInputs;

// A successful read lends writable bytes until the matching call with a null path.
typedef union {
  uint64_t alignment;
  unsigned char bytes[30 * sizeof(void*)];
} XpPluginMetadataStorage;
typedef struct {
  uint8_t* data;
  size_t len;
} XpPluginBuffer;
bool xp_native_plugin_metadata(XpPluginMetadataStorage*, const char* path, XpPluginBuffer*);
typedef struct {
  void* ctx;
  void (*text)(void*, uint32_t field, XpPluginSpan);
  void (*header)(void*, XpPluginSpan key, XpPluginSpan value);
  void (*reserve)(void*, size_t count);
} XpPluginRequest;
XpJsonView xp_plugin_resolve(XpJsonView, XpPluginSpan);
// Request field order is URL, method, body. Both headers and optional
// lists_headers retain JSON insertion order. Only browse passes a lists sink.
bool xp_plugin_read_request(XpJsonView, XpPluginSpan default_method, const XpPluginRequest*,
                            const XpPluginRequest* lists);

// A scan owns one directory cursor. name is valid until next/root; append must
// copy retained names/paths. find candidates own their path until candidate or
// clear is called again. No cursor or path survives the enclosing API call.
typedef struct {
  void* ctx;
  bool (*root)(void*, size_t);
  bool (*next)(void*);
  bool (*directory)(void*);
  XpPluginSpan (*name)(void*);
  bool (*seen)(void*);  // Null when Rust owns the set of claimed names.
  void (*claim)(void*);
  void (*path)(void*, size_t);
  bool (*marker)(void*, const char*);
  void (*append)(void*, bool js, bool device, bool manifest);
} XpPluginLocationOps;
bool xp_plugin_scan(const XpPluginLocationOps*, bool existence_only);
typedef struct {
  void* ctx;
  bool (*candidate)(void*, size_t);
  bool (*quarantined)(void*);
  void (*clear)(void*);
} XpPluginFindOps;
void xp_plugin_find(const XpPluginFindOps*, bool enabled, bool quarantine);
// Validates book metadata and normalizes unquoted, zero-padded integer IDs in memory.
bool xp_plugin_saved_document(const uint8_t*, size_t, bool token, XpJsonView*);
bool xp_plugin_sidecar_document(uint8_t* data, size_t len);
// Only input preparation borrows the HAL read operation. A null result means
// failure. Successful bytes remain in buffer until files->release.
typedef XpPluginSpan (*XpPluginReadToken)(const void* file, void* buffer);
// Saved; Failed for a refused path, a document over 2048 bytes or a failed
// write; NoMemory when the token document cannot be allocated (nothing is written).
typedef enum { XP_PLUGIN_TOKEN_SAVED, XP_PLUGIN_TOKEN_FAILED, XP_PLUGIN_TOKEN_NO_MEMORY } XpPluginTokenSave;
XpPluginTokenSave xp_plugin_save_token(const XpPluginFiles*, void* buffer, const void* file, XpPluginSpan path,
                                       XpPluginSpan value);

typedef struct {
  const char* key;
  const char* value;
} XpPluginVar;
typedef struct {
  uint32_t sequence;
} XpPluginSequence;
typedef struct {
  void* ctx;
  uint32_t (*random)(void*);
  int64_t (*time)(void*);
  bool (*bytes)(void*, XpPluginSpan);
  void (*append)(void*, const XpPluginSubscriber*, size_t);
  void (*oversize)(void*, size_t);
} XpPluginEmitOps;
// Pinned caller storage for the native JSON/line and outbox-file contexts.
// The pointed-to objects stay at the same address until their matching destroy call.
typedef union {
  uint64_t alignment;
  unsigned char bytes[24 * sizeof(void*)];
} XpPluginEventStorage;
typedef union {
  uint64_t alignment;
  unsigned char bytes[12 * sizeof(void*)];
} XpPluginAppendStorage;
void xp_plugin_emit(const XpPluginSubscriber table[XP_PLUGIN_MAX_EVENT_PLUGINS], XpPluginSequence*, uint32_t event,
                    const XpPluginVar*, size_t count, const XpPluginEmitOps*);
// Only native SDK operations borrow this scratch. The response outlives close
// and any borrowed token view expires when the exchange is destroyed.
typedef struct {
  const XpHttpLeaves* leaves;
  void* ctx;
  XpPluginSend send;
  XpPluginClose close;
  XpPluginSpan token_path;
} XpPluginTransport;
// A catalog borrows its session, templates and token for one synchronous call.
// prepare expands the password request into caller storage. release destroys
// both exchange and expanded request before the token file is written.
typedef struct {
  void* ctx;
  void* minted;
  XpPluginReadToken read;
  void (*clear)(void*, bool token);
  void* (*fields)(void*, bool metadata, size_t);
  void* (*field)(void*, bool key);
  bool (*prepare)(void*, void* storage, XpPluginTransport*);
  void (*release)(void*, void* storage);
  void (*adopt)(void*);
} XpPluginCatalogAuth;
// Null previous status loads config and token. Otherwise only 401/403 can retry.
bool xp_plugin_catalog_credentials(const XpPluginInputs*, const XpPluginCatalogAuth*, bool password,
                                   const int32_t* previous);

void xp_event_drain(bool display, size_t lines, size_t max, uint32_t limit);
uint32_t xp_event_now();
const XpPluginSubscriber* xp_event_table();
XpPluginSpan xp_event_file(void* storage, const char* path, size_t limit);
bool xp_event_write(const char* path, XpPluginSpan data);
bool xp_event_exists(const char* path);
void xp_event_remove(const char* path);
bool xp_event_rename(const char* from, const char* to);
void xp_event_denied(const char* path, bool manifest);
void xp_event_restore_error(const char* path);
void xp_event_finished(const XpPluginSubscriber* sub, bool failed, bool stalled);
void xp_event_commit(const char* path);
const XpLibraryIo* xp_event_library(void* storage, uint8_t** dirty);
void xp_event_request(void* storage, size_t count);
void xp_event_header(void* storage, XpPluginSpan key, XpPluginSpan value);
bool xp_event_prepare(void* storage, XpPluginSpan url, const char* method, XpPluginSpan body, const char* dest,
                      uint32_t start, uint32_t limit, XpPluginTransport* ops);
void xp_event_release(void* storage);

#ifdef __cplusplus
}
#endif
