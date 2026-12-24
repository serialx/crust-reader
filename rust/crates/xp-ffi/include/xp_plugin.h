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
typedef enum { XP_PLUGIN_DRAIN_REWRITE, XP_PLUGIN_DRAIN_FINISHED } XpPluginDrainDiagnostic;
typedef enum {
  XP_PLUGIN_TOKEN_FILE,
  XP_PLUGIN_TOKEN_PATH,
  XP_PLUGIN_CONFIG_FILE,
  XP_PLUGIN_AUTH_TYPE,
  XP_PLUGIN_AUTH_TOKEN_PATH,
  XP_PLUGIN_TOAST,
  XP_PLUGIN_DEST
} XpPluginManifestField;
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
typedef struct {
  bool (*available)(void*);
  void (*remove)(void*);
  bool (*rewrite)(void*, size_t);
  void (*diagnostic)(void*, uint32_t, bool);
} XpPluginDrainOps;
// EXISTS/BACKUP/RENAME/RESTORE -> bool; other results ignored. The context owns
// destination/temp/backup paths. COMMIT and RESTORE_ERROR notify the caller;
// successful rename removes backup before COMMIT, failure attempts restoration.
typedef enum {
  XP_PLUGIN_INSTALL_EXISTS,
  XP_PLUGIN_INSTALL_REMOVE_BACKUP,
  XP_PLUGIN_INSTALL_BACKUP,
  XP_PLUGIN_INSTALL_RENAME,
  XP_PLUGIN_INSTALL_RESTORE,
  XP_PLUGIN_INSTALL_REMOVE_TEMP,
  XP_PLUGIN_INSTALL_COMMIT,
  XP_PLUGIN_INSTALL_RESTORE_ERROR
} XpPluginInstallOp;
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
typedef enum {
  XP_PLUGIN_HEADER,
  XP_PLUGIN_DESTINATION,
  XP_PLUGIN_BODY,
  XP_PLUGIN_URL,
  XP_PLUGIN_MESSAGE
} XpPluginTemplate;
typedef enum {
  XP_PLUGIN_DELIVERY_ATTEMPT,
  XP_PLUGIN_DELIVERY_HEADERS,
  XP_PLUGIN_DELIVERY_SENT,
  XP_PLUGIN_DELIVERY_RELEASE,
  XP_PLUGIN_DELIVERY_REJECTED,
  XP_PLUGIN_DELIVERY_ACCEPT_TOKEN,
  XP_PLUGIN_DELIVERY_FINISH
} XpPluginDeliveryOp;
// One outbox owns token and configuration. select binds a handler until FINISH.
// A delivered line with a toast skips FINISH: the outbox keeps its expanded
// message and metadata until the driver calls toast.
// HEADERS selects the request (argument 1 for auth), returning its header count.
// expand copies one template into mutable native scratch. RELEASE drops the
// request before mint/retry. Pair spans borrow config or per-line metadata.
typedef struct {
  const XpPluginInputs* inputs;
  XpPluginSpan auth_type, auth_url;
  void *metadata_file, *id, *pattern, *value, *minted;
  XpPluginOps delivery, install;
  size_t count;
  int32_t (*event_at)(void*, size_t);
  XpPluginSpan (*select)(void*, size_t, int64_t timestamp, bool* download, bool* toast);
  bool (*pair)(void*, bool metadata, size_t, XpPluginSpan*, XpPluginSpan*);
  void* (*expand)(void*, uint32_t field, size_t index);
  void (*replace)(void*, size_t pos, size_t len, XpPluginSpan);
  const XpLibraryIo* (*library)(void* storage, uint8_t** dirty);
} XpPluginDelivery;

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
  bool (*seen)(void*);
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
  void* ctx;
  void (*text)(void*, uint32_t field, XpPluginSpan value, bool relative);
  // Initializes the native request output for auth (0) or the current handler (1).
  void (*request)(void*, uint32_t field, XpPluginRequest*);
  void (*reserve)(void*, size_t);
  void (*begin_handler)(void*, int32_t event);
  void (*end_handler)(void*);
} XpPluginManifestOps;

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
typedef enum { XP_PLUGIN_RESPONSE, XP_PLUGIN_DOWNLOAD, XP_PLUGIN_MINT } XpPluginTransfer;

// Pinned stack loans. A null output, or a null subscriber for file, destroys the
// corresponding live context. Only the file loan is live while toast draws.
typedef struct {
  const XpPluginSubscriber* subscribers;
  void* renderer;
  bool (*available)(void* attempts);
  const XpPluginDrainOps* (*file)(void* storage, const XpPluginSubscriber*, void* renderer, void* attempts);
  XpPluginSpan (*read)(void*);
  // storage holds XP_PLUGIN_MANIFEST_WORDS from a successful read until release.
  XpPluginSpan (*manifest)(void*, void* storage, XpPluginManifestOps*);
  void (*release_manifest)(void*, void* storage);
  size_t (*handlers)(void*);
  void (*inputs)(void*, XpPluginInputs*);
  // Successful reads lend exclusive, writable bytes until files->release.
  XpPluginReadToken read_token;
  // fields reserves output pairs. Each field returns a new key or its value.
  void* (*fields)(void* ctx, bool metadata, size_t count);
  void* (*field)(void* pairs, bool key);
  void (*prefix)(void* pairs, bool metadata);
  void (*delivery)(void* storage, void* file, const XpPluginInputs*, XpPluginDelivery*);
  // Lends the message of the last delivered line, with a zero byte after it.
  // shown releases it and returns nothing.
  XpPluginSpan (*toast)(void* file, bool shown);
  bool (*transport)(void* storage, void* delivery, uint32_t kind, XpPluginTransport*);
  // Separate, synchronous XP_PLUGIN_SLEEP_WORDS loans. Null ops releases the
  // connect buffer. The attempt budget needs no destructor.
  void (*connect)(void* storage, XpPluginConnectOps* ops);
  void (*budget)(void* storage, size_t attempts, uint32_t elapsed_ms);
} XpPluginOutbox;
extern const XpPluginOutbox XP_PLUGIN_OUTBOX;
void xp_plugin_drain_all(void* renderer, size_t budget, void* attempts);
#ifdef __cplusplus
}
#endif
