#pragma once
#include "xp_ffi.h"
#include "xp_ui.h"
#include "xp_ui_settings.h"
#ifdef __cplusplus
extern "C" {
#endif

// Private KOReader screen family. Descriptors are aligned and live for each
// call. Services borrow text/resources; no callback retains pointers. Run
// callbacks may publish a separate model, but cannot reenter the same run.
typedef enum { XP_KO_SYNC = 0, XP_KO_AUTH = 1, XP_KO_SIGNUP = 2 } XpKoKind;
typedef enum {
  XP_KO_WIFI = 0,
  XP_KO_CONNECTING,
  XP_KO_SYNCING,
  XP_KO_RESULT,
  XP_KO_UPLOADING,
  XP_KO_UPLOADED,
  XP_KO_SYNCHRONIZED,
  XP_KO_MISSING,
  XP_KO_FAILED,
  XP_KO_NO_CREDENTIALS,
  XP_KO_AUTHENTICATING,
  XP_KO_AUTHENTICATED
} XpKoPhase;
typedef struct {
  uint32_t auto_return_at;
  uint8_t kind, phase, selected, smart, plugin, wifi_activated, touch_armed, pending_back;
} XpKoState;
typedef enum {
  XP_KO_NO_MESSAGE = 0,
  XP_KO_HASH,
  XP_KO_HASH_FAILED,
  XP_KO_CLIPPINGS,
  XP_KO_CLIPPINGS_FAILED,
  XP_KO_FETCH,
  XP_KO_UPLOAD,
  XP_KO_SAVE_FAILED,
  XP_KO_WIFI_FAILED,
  XP_KO_AUTH_BUSY,
  XP_KO_AUTH_OK,
  XP_KO_USER_EXISTS,
  XP_KO_SERVICE_ERROR
} XpKoMessage;
// Callback operations are resource access or visible effects. Return values
// are 0/1 for predicates, KOReaderSyncClient::Error for requests.
typedef enum {
  XP_KO_PUBLISH = 0,
  XP_KO_REPAINT,
  XP_KO_MARK_RETURN,
  XP_KO_RETURN_READER,
  XP_KO_HASH_PRIMARY,
  XP_KO_HASH_ALTERNATE,
  XP_KO_FETCH_PRIMARY,
  XP_KO_FETCH_ALTERNATE,
  XP_KO_ADOPT_ALTERNATE,
  XP_KO_LOAD_BOOK,
  XP_KO_CLIP_SYNC = 13,
  XP_KO_RELEASE_BOOK = 16,
  XP_KO_UPLOAD_SEND,
  XP_KO_RADIO_STOP,
  XP_KO_AUTH_REQUEST,
  XP_KO_DIAGNOSTIC,
  XP_KO_INITIALIZE,
  XP_KO_HAS_CREDENTIALS,
  XP_KO_ACTIVATE_WIFI,
  XP_KO_DISABLE_SLEEP,
  XP_KO_PLUGIN_PROGRESS,
  XP_KO_JOIN_FAILED
} XpKoOperation;
typedef enum { XP_KO_DIAG_SMART_MISSING = 0, XP_KO_DIAG_SMART_DECISION, XP_KO_DIAG_SMART_UNKNOWN } XpKoDiagnostic;
typedef struct {
  void* context;
  uint32_t (*call)(void*, uint32_t operation, uint32_t a, uint32_t b);
} XpKoServices;
typedef struct {
  float local_percentage;
  uint8_t smart, clippings, rich, metadata, extended, signup, reserved[2];
} XpKoOptions;
// Actions returned by update: NONE/ACTIVATE/CANCEL use the common UI values;
// ACTIVATE value 0 applies remote, 1 uploads local, 2 starts a missing-record
// upload, and 3 finishes authentication. CANCEL returns to the reader.
void xp_ui_koreader_init(XpKoState*, uint8_t kind, uint8_t smart, uint8_t plugin);
void xp_ui_koreader_publish(XpKoState*, uint8_t phase, uint8_t selected);
void xp_ui_koreader_mark_return(XpKoState*, uint32_t now);
uint8_t xp_ui_koreader_busy(const XpKoState*);
XpUiInterest xp_ui_koreader_interest(const XpKoState*, uint32_t now);
XpUiEffect xp_ui_koreader_update(XpKoState*, const XpUiInput*);
// Synchronous orchestration over platform/book/service leaves. Entry can
// queue the Wi-Fi owner. Neither its callbacks nor the drain retain services.
typedef enum { XP_KO_INIT_FAILED, XP_KO_READY, XP_KO_FROZEN } XpKoInit;
// Entry and Wi-Fi results select the next native continuation. Only RUN
// borrows options and progress, inside the existing reentry and power-save guards.
typedef enum { XP_KO_ENTER, XP_KO_CONNECTED, XP_KO_CANCELLED, XP_KO_RUN } XpKoEvent;
typedef enum { XP_KO_DONE, XP_KO_WAIT_WIFI, XP_KO_START_SYNC } XpKoNext;
// Strings and the cache-only book are borrowed from the activity after LoadBook.
// select copies the result and may move the chosen record, ending the string loans.
typedef struct {
  XpSyncSpan path, rich_path;
  float percentage;
  XpSyncRich rich;
  uint8_t has_rich;
} XpKoRecord;
typedef struct {
  void* book;
  XpSyncPosition local;
  XpKoRecord primary, alternate;
} XpKoRecords;
typedef struct {
  XpSyncSpan isbn, asin, series;
  float index;
  uint8_t has_index;
} XpKoMetadata;
// write lends the optional sync book through extended metadata lookup. Null rich and filename pointers
// omit those fields. The filename borrows path and is not NUL-terminated.
typedef struct {
  XpSyncSpan path;
  int32_t spine, page, pages;
  uint16_t paragraph;
  uint8_t has_paragraph;
  void* (*write)(void*, const XpSyncRich*, const XpSyncSpan* filename);
  void (*extended)(void*, const XpKoMetadata*);
  void (*sidecar)(void*);
} XpKoUpload;
typedef struct {
  XpKoUpload upload;
  void (*read)(void*, uint8_t alternate, XpKoRecords*);
  void (*select)(void*, uint8_t compared, uint8_t use_alternate, const XpSyncPosition*);
} XpKoProgress;
uint8_t xp_ui_koreader_sync(uint8_t event, uint8_t plugin, const XpKoOptions*, const XpKoServices*,
                            const XpKoProgress*);
void xp_ui_koreader_upload(const XpKoOptions*, const XpKoServices*, const XpKoUpload*);
void xp_ui_koreader_auth(uint8_t signup, const XpKoServices*);
void xp_ui_koreader_save(const XpKoServices*, XpSyncSpan cache, const XpSyncPosition*);

typedef struct {
  XpUiListStyle list;
  XpUiRect safe, header;
  int32_t small_font, fixed_font;
  int16_t header_bottom, hints_height, spacing, space_xs, space_sm, space_md, space_lg;
  int16_t body_height, small_height, fixed_height;
  uint8_t touch, has_device, reserved[2];
} XpKoLayout;
// Resources: 1 header, 2 hints, 3 status/error, 4 remote chapter,
// 5 remote value, 6 remote device, 7 local chapter, 8 local value,
// 9 apply icon, 10 upload icon; 64..83 are semantic translation resources.
// Render-lock loan. Only resources 3..8 borrow activity strings. On replay
// the caller supplies the published scene and leaves state/layout/buffer null.
typedef struct {
  void* owner;
  const char* (*text)(void*, uint32_t);
  void (*publish)(void*, const XpUiScene*);
  const uint8_t* icons[2];
  void* bands;
  uint8_t language;
} XpKoView;
// The catalog shell adds a title with the search icon, the 32 px page icons
// (index from the command resource) and a QR code of labels[0].
typedef enum {
  XP_KO_TITLE,
  XP_KO_HINTS,
  XP_KO_ICON,
  XP_KO_LABEL,
  XP_KO_CENTERED,
  XP_KO_SEARCH_TITLE,
  XP_KO_PAGE_ICON,
  XP_KO_QR
} XpKoLeaf;
typedef struct {
  XpKoLeaf (*resolve)(const XpKoView*, const XpUiCommand*, const char** labels, const uint8_t** mask);
  bool* delivered;   // Only row replay writes a result instead of installing a frame.
  const char* name;  // Band log name; null keeps the KOReader names.
  // Band-only progress window: a nonzero window height asks the installed
  // frame for ListBandPresentation::progressWindow(window, previous) and
  // writes its result to windowed.
  XpUiRect window;
  uint32_t previous;
  bool* windowed;
  // Catalog popup (CatalogUiActivity::renderCatalogPopup): the presented
  // receipt whose header sample the title keeps. Null samples the header.
  const void* header;
} XpKoLabels;
uint8_t xp_ui_koreader_view(const XpKoState*, const XpKoLayout*, const XpUiBuffer*, XpUiScene*, const XpKoView*);
// Settings policy reuses the existing Rust settings list and U4 keyboard.
// Edit effects are private to settings; NONE leaves disabled rows unchanged.
typedef enum { XP_KO_EDIT_KEYBOARD = 4, XP_KO_EDIT_POPUP, XP_KO_EDIT_SAVE, XP_KO_EDIT_AUTH } XpKoEditEffect;
XpUiEffect xp_ui_koreader_edit(uint8_t row, uint8_t value, uint8_t has_credentials);
uint16_t xp_ui_koreader_label(uint8_t row);
uint8_t xp_ui_koreader_url_empty(const uint8_t*, uint32_t);
#ifdef __cplusplus
}
#endif
