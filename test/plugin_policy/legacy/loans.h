#pragma once
// Removed native outbox ABI for the frozen fd624d61d service.
#define XpPluginLocationOps LivePluginLocationOps
#define xp_plugin_scan live_plugin_scan
#include <xp_plugin.h>
#undef xp_plugin_scan
#undef XpPluginLocationOps
extern "C" {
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
typedef struct {
  void* ctx;
  XpPluginSpan (*read)(void*, const XpPluginSubscriber*);
} XpPluginConnectOps;
bool xp_plugin_wants_connect(const XpPluginSubscriber table[XP_PLUGIN_MAX_EVENT_PLUGINS], const XpPluginConnectOps*);
constexpr size_t XP_PLUGIN_OUTBOX_WORDS = 88;
constexpr size_t XP_PLUGIN_MANIFEST_WORDS = 36;
constexpr size_t XP_PLUGIN_DELIVERY_WORDS = 104;
constexpr size_t XP_PLUGIN_SLEEP_WORDS = 8;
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

typedef struct {
  void* ctx;
  void (*text)(void*, uint32_t field, XpPluginSpan value, bool relative);
  // Initializes the native request output for auth (0) or the current handler (1).
  void (*request)(void*, uint32_t field, XpPluginRequest*);
  void (*reserve)(void*, size_t);
  void (*begin_handler)(void*, int32_t event);
  void (*end_handler)(void*);
} XpPluginManifestOps;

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
}
