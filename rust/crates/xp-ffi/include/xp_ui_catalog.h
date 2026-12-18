#pragma once
#include "xp_ui.h"
#ifdef __cplusplus
extern "C" {
#endif

// Private catalog-family ABI. Descriptors are aligned, disjoint, and live for
// each call. Callbacks borrow strings through painting; no reentry or retention.
typedef enum {
  XP_UI_CATALOG_SERVERS,
  XP_UI_CATALOG_EDITOR,
  XP_UI_CATALOG_BROWSER,
  XP_UI_CATALOG_PLUGINS,
  XP_UI_CATALOG_HUB
} XpUiCatalogKind;
typedef enum {
  XP_UI_CATALOG_CHECK_WIFI,
  XP_UI_CATALOG_WIFI_SELECTION,
  XP_UI_CATALOG_SEARCH_INPUT,
  XP_UI_CATALOG_LOADING,
  XP_UI_CATALOG_BROWSING,
  XP_UI_CATALOG_DOWNLOADING,
  XP_UI_CATALOG_ERROR,
  XP_UI_CATALOG_PLUGIN_PICKER,
  XP_UI_CATALOG_LIST_PICKER,
  XP_UI_CATALOG_DONE,
  XP_UI_CATALOG_NO_TOKEN,
  XP_UI_CATALOG_AUTH = 11
} XpUiCatalogMode;
typedef struct {
  XpUiListState list;
  uint32_t progress, total, last_progress_ms;
  int32_t last_percent, server_index;
  uint8_t kind, mode, search_pending, cancel;
  uint8_t picker, new_server, save_error, reserved;
  int32_t page, current_list;
  uint32_t auth_next_poll_ms;
  uint8_t plugin_flags, popup, ignore_back, long_press;
} XpUiCatalogState;
typedef struct {
  const char *label, *subtitle, *value, *heading;
} XpUiCatalogRow;
typedef struct {
  void* context;
  uint8_t (*row)(void*, uint16_t, XpUiCatalogRow*);
  const char* (*text)(void*, uint32_t);
  int32_t (*width)(void*, const char*, int32_t, uint8_t);
  int32_t (*height)(void*, const char*, int32_t, uint8_t, uint8_t, int16_t);
  int32_t (*line)(void*, int32_t);
  uint16_t count, reserved;
} XpUiCatalogResources;
typedef struct {
  XpUiListStyle list;
  XpUiRect safe, search_button;
  int32_t small_font, title_font, notice_font;
  int16_t top_padding, header_height, hints_height, spacing, tab_height, side_padding;
  int16_t space_md, button_height;
  int32_t page_current, page_total;
  uint8_t touch, search, pages, control_radius;
  int16_t popup_padding, popup_gap, popup_side_margin, selection_padding;
  uint8_t popup_radius, popup_border;
  uint16_t reserved;
} XpUiCatalogLayout;
typedef struct {
  XpUiRect row_area;
  int32_t first_index;
  int16_t offsets[32], heights[32];
  XpUiInteraction controls[6];
  uint8_t rows, control_count;
  uint16_t reserved;
} XpUiCatalogHits;
enum { XP_UI_CATALOG_SEARCH = 4, XP_UI_CATALOG_RETRY = 5, XP_UI_CATALOG_PAGE = 6, XP_UI_CATALOG_CANCEL_TRANSFER = 7 };
enum {
  XP_UI_CATALOG_COMPLETE = 8,
  XP_UI_CATALOG_REDRAW = 9,
  XP_UI_CATALOG_POLL_AUTH = 10,
  XP_UI_CATALOG_UNINSTALL = 11,
  XP_UI_CATALOG_HUB_OPTION = 12
};
enum { XP_UI_CATALOG_TRUNCATION = 0x8000000du };
enum { XP_UI_CATALOG_XML = 1, XP_UI_CATALOG_MORE = 2, XP_UI_CATALOG_DEVICE_CODE = 4 };
// Plugin paging state is caller-owned; callbacks do not run during these calls.
typedef struct {
  size_t start, limit, seen;
  uint8_t more;
} XpUiCatalogWindow;
uint8_t xp_ui_catalog_window_take(XpUiCatalogWindow*, uint8_t eligible);
enum { XP_UI_CATALOG_TEMPLATE_PAGE = 1, XP_UI_CATALOG_TEMPLATE_OFFSET = 2, XP_UI_CATALOG_TEMPLATE_LIMIT = 4 };
uint8_t xp_ui_catalog_page_template(const char*, size_t);
// Returns -1 for Previous, item_count for Next, or the item index; mutates page
// only for pager rows. The caller then performs the existing fetch operation.
int32_t xp_ui_catalog_item(XpUiCatalogState*, int32_t row, int32_t item_count);
// Returns the initial command capacity for this visit.
uint16_t xp_ui_catalog_init(XpUiCatalogState*, uint8_t kind, int32_t server_index, uint8_t picker);
typedef enum {
  XP_UI_CATALOG_FOLLOW,
  XP_UI_CATALOG_RESET,
  XP_UI_SERVER_ACTIVATE,
  XP_UI_SERVER_ENTER,
  XP_UI_SERVER_EDITOR_RETURN
} XpUiCatalogSelection;
// The returned effect carries a selection action and the server index for Browse or Edit.
typedef enum {
  XP_UI_SELECTION_NONE,
  XP_UI_SERVER_BROWSE,
  XP_UI_SERVER_ADD_FROM_PICKER,
  XP_UI_SERVER_EDIT,
  XP_UI_SERVER_FOLDER,
  XP_UI_SERVER_FORMAT,
  XP_UI_SERVER_RELOAD,
  XP_UI_SERVER_RELOAD_AND_RESET
} XpUiSelectionAction;
// Pass the row for Follow/Reset, the current server count for Activate, otherwise zero.
XpUiEffect xp_ui_catalog_select(XpUiCatalogState*, uint8_t event, int32_t value);
void xp_ui_catalog_mode(XpUiCatalogState*, uint8_t mode);
uint8_t xp_ui_catalog_awake(const XpUiCatalogState*);
// Pass state under the model lock for mode changes and progress, null for other events.
uint8_t xp_ui_catalog_network(XpUiCatalogState*, uint8_t event, uint32_t value, uint32_t extra, uint32_t now_ms);
typedef struct {
  uint16_t count;
  uint8_t search, pages;
} XpUiCatalogFacts;
typedef enum { XP_UI_CATALOG_FRAME, XP_UI_CATALOG_LONG_TOUCH, XP_UI_CATALOG_REJECTED } XpUiCatalogEvent;
typedef enum {
  XP_UI_CATALOG_SILENT,
  XP_UI_CATALOG_TAP,
  XP_UI_CATALOG_HOLD,
  XP_UI_CATALOG_HOLD_CONFIRM
} XpUiCatalogFeedback;
typedef enum { XP_UI_CATALOG_COMMIT, XP_UI_CATALOG_FAILED, XP_UI_CATALOG_WAIT_FOR_INPUT } XpUiCatalogPublication;
// Returns whether to probe for a long touch. Pass null to omit ordinary frame interest.
uint8_t xp_ui_catalog_interest(const XpUiCatalogState*, uint32_t now_ms, XpUiInterest* frame);
// Input reserved carries XpUiCatalogEvent (zero for mapped frames). Null hits close routing.
// The returned effect carries XpUiCatalogFeedback in reserved[0] and catalog::Input in reserved[1].
XpUiEffect xp_ui_catalog_update(XpUiCatalogState*, const XpUiSceneGate*, const XpUiCatalogHits*, const XpUiInput*,
                                XpUiCatalogFacts);
// Returns true only for a current commit. Rejection clears transient input and arms suppression.
uint8_t xp_ui_catalog_publish(XpUiCatalogState*, XpUiSceneGate*, const XpUiCatalogState* painted,
                              const XpUiListState* next, uint8_t event);
// The render lock serializes these steps. Each call borrows only its named
// descriptor. Layout and capture also require the visit's resource lock.
typedef struct {
  const XpUiCatalogState* state;
  const XpUiCatalogLayout* layout;
  const XpUiCatalogResources* resources;
  const XpUiBuffer* buffer;
  XpUiListState* next;
  XpUiScene* scene;
  XpUiCatalogHits* hits;
  // Popup only. The buffer has space for the base followed by 24 modal commands.
  const XpUiCommand* base;
  uint16_t base_count;
  uint8_t (*in_flash)(const char*);
} XpUiCatalogBuild;

typedef struct {
  const char *title, *qr;
  uint16_t count;
  uint8_t popup, search, save_error;
  char strings[200];
} XpUiCatalogLabels;

typedef struct {
  XpUiCommand* commands;
  const char** labels;
  uint16_t count;
} XpUiCatalogDetach;

// Start with the title and zero scratch. Each Label asks for the next
// handle. Clip borrows one prepared line for the next call only. Spill
// restarts with an exact overflow allocation and a fresh title loan.
typedef struct {
  XpUiCatalogLabels* saved;
  char* layout_bytes;
  const XpUiCatalogDetach* detach;
  uint16_t capacity;
  uint8_t (*in_flash)(const char*);
  const char* value;
  char* extra;
  size_t extra_size;
  uint32_t handle;
  const XpUiCommand* clip;
  // Private Rust cursor. No row pointer survives a capture step.
  uint16_t index, used[3];
  size_t spill;
} XpUiCatalogCapture;

typedef struct {
  XpUiScene* scene;
  const XpUiCatalogLabels* saved;
  const XpUiCommand* commands;
  uint16_t recorded;
  uint8_t rows;
} XpUiCatalogReplay;

typedef struct {
  const XpUiCatalogState* state;
  const XpUiScene* scene;
  uint32_t visit, previous;
  int16_t width, height, top, bottom;
  XpUiRect region;
  uint8_t bands, window;
} XpUiCatalogPaint;

typedef union {
  const XpUiCatalogBuild* build;
  XpUiCatalogCapture* capture;
  const XpUiCatalogDetach* detach;
  const XpUiCatalogReplay* replay;
  XpUiCatalogPaint* paint;
} XpUiCatalogWork;
typedef enum {
  XP_CATALOG_BUILD,
  XP_CATALOG_CAPTURE,
  XP_CATALOG_COMMIT_LABELS,
  XP_CATALOG_REPLAY,
  XP_CATALOG_PAINT
} XpUiCatalogStep;
typedef enum {
  XP_CATALOG_INVALID,
  XP_CATALOG_READY,
  XP_CATALOG_GROW,
  XP_CATALOG_POPUP,
  XP_CATALOG_ROWS,
  XP_CATALOG_BUFFER,
  XP_CATALOG_BANDS,
  XP_CATALOG_SAVE_ERROR,
  XP_CATALOG_LABEL,
  XP_CATALOG_CLIP,
  XP_CATALOG_SPILL
} XpUiCatalogResult;
XpUiCatalogResult xp_ui_catalog_view(uint8_t step, XpUiCatalogWork);
#ifdef __cplusplus
}
#endif
