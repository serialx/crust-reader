#pragma once
#include "xp_ffi.h"

#ifdef __cplusplus
extern "C" {
#endif

#define XP_UI_ABI_VERSION 2
#define XP_UI_MAX_COMMANDS 256
#define XP_UI_MAX_TEXT 4096
#define XP_UI_MAX_INTERACTIONS 64

typedef struct {
  int16_t x, y, w, h;
} XpUiRect;
typedef enum {
  XP_UI_FILL,
  XP_UI_STROKE,
  XP_UI_LINE,
  XP_UI_TEXT,
  XP_UI_BITMAP,
  XP_UI_PAGE,
  XP_UI_CLIP,
  XP_UI_TRANSLATE,
  XP_UI_POP,
  XP_UI_CLEAR,
  XP_UI_TEXT_HANDLE,
  XP_UI_TRIANGLE,
  XP_UI_HINT_TEXT,
  XP_UI_INK_SHADE
} XpUiCommandKind;

typedef enum { XP_UI_NONE, XP_UI_FAST, XP_UI_HALF, XP_UI_FULL } XpUiRefresh;
typedef enum { XP_UI_EFFECT_NONE, XP_UI_CANCEL, XP_UI_ACTIVATE, XP_UI_SCROLL } XpUiEffectKind;

typedef struct {
  XpUiRect rect;
  uint32_t resource, generation;
  int32_t font;
  uint16_t text_start, text_len;
  uint8_t kind, paint, radius, width;
  uint8_t style, align, max_lines, corners;
} XpUiCommand;
typedef struct XpUiPlan XpUiPlan;
typedef struct {
  const uint8_t* bits;
  XpUiRect rect;
  uint16_t width, height;
  uint8_t mode, rotation, flags;
} XpPlanImage;
typedef struct {
  int16_t xy[6];
} XpPlanTriangle;
enum { XP_PLAN_PACKED_BITS = 8 }; /* Continuous MSB-first input, copied into padded plan rows. */
/* The page layer owns its resolved native placements until the plan is dropped. */
bool xp_ui_plan_page_source(XpUiPlan*, const uint8_t* data, size_t length, int32_t font, int32_t x, int32_t y,
                            XpUiRect bounds, XpGlyphClip clip, uint8_t orientation);
void xp_ui_plan_image(XpUiPlan*, const XpPlanImage*, XpGlyphClip, uint8_t, bool);
uint8_t* xp_ui_plan_stage_mask(XpUiPlan*, XpUiRect visible, uint8_t orientation, bool white);
bool xp_ui_plan_workspace(XpUiPlan*, size_t temporaryBytes);
void xp_ui_plan_refuse(XpUiPlan*);
void xp_ui_plan_triangle(XpUiPlan*, XpPlanTriangle, XpGlyphClip, uint8_t, uint8_t);
XpUiPlan* xp_ui_plan_create(uint16_t width, uint16_t height, size_t budget);
void xp_ui_plan_drop(XpUiPlan*);
void xp_ui_plan_clear(XpUiPlan*, uint8_t byte);
bool xp_ui_plan_ready(const XpUiPlan*);
// Compare before and after one text call to detect a fully clipped run.
uint32_t xp_ui_plan_text_cursor(const XpUiPlan*);
size_t xp_ui_plan_bytes(const XpUiPlan*);
uint32_t xp_ui_plan_signature(const XpUiPlan*, uint32_t seed);
bool xp_ui_plan_shape(XpUiPlan*, const XpUiCommand*, XpGlyphClip, uint8_t orientation);
bool xp_ui_plan_replay(const XpUiPlan*, const XpGlyphTarget*);
void xp_ui_plan_text(XpUiPlan*, const XpNativeProvider*, int32_t, const uint8_t*, size_t, uint8_t, int8_t, int32_t,
                     uint8_t, void*, const void* const* (*)(void*, const uint8_t*, size_t), XpGlyphPaint*, XpGlyphMiss,
                     bool (*)(const uint8_t*));
typedef struct {
  XpUiRect rect;
  uint32_t action;
  int32_t value;
  uint32_t generation;
  uint16_t inputs, flags;
} XpUiInteraction;
typedef struct {
  const XpUiCommand* commands;
  const uint8_t* text;
  const XpUiInteraction* interactions;
  uint32_t generation;
  uint16_t command_count, text_len, interaction_count;
  uint8_t refresh, reserved;
} XpUiScene;
// A preview command lends either a live destination or a previously captured
// sample. The recorder consumes the title during that same resource call.
typedef struct {
  struct StatusPreviewSample* capture;
  const struct StatusPreviewSample* frozen;
  const char* title;
} XpUiPreviewDraw;
typedef struct {
  void* context;
  bool (*valid)(void*, uint32_t, uint32_t);
  bool (*resource)(void*, XpUiPlan*, const XpUiCommand*, XpUiRect, const uint8_t*, size_t);
  XpUiPreviewDraw* preview;
} XpUiRecorder;
bool xp_ui_plan_scene(XpUiPlan*, const XpUiScene*, uint8_t orientation, XpGlyphClip clip, const XpUiRecorder*,
                      bool* truncated);
// Named bits cover every MappedInputManager button, including independent axes.
typedef enum {
  XP_UI_BACK = 1u << 0,
  XP_UI_CONFIRM = 1u << 1,
  XP_UI_NAV_NEXT = 1u << 2,
  XP_UI_NAV_PREVIOUS = 1u << 3,
  XP_UI_LEFT = 1u << 4,
  XP_UI_RIGHT = 1u << 5,
  XP_UI_UP = 1u << 6,
  XP_UI_DOWN = 1u << 7,
  XP_UI_POWER = 1u << 8,
  XP_UI_PAGE_BACK = 1u << 9,
  XP_UI_PAGE_FORWARD = 1u << 10,
  XP_UI_SCREEN_LEFT = 1u << 11,
  XP_UI_SCREEN_RIGHT = 1u << 12,
  XP_UI_SCREEN_UP = 1u << 13,
  XP_UI_SCREEN_DOWN = 1u << 14
} XpUiButton;
typedef enum { XP_UI_TOUCH_PRESSED = 1, XP_UI_TOUCH_RELEASED = 2, XP_UI_TOUCH_HELD = 4 } XpUiTouch;
typedef enum { XP_UI_SWIPE_NONE, XP_UI_SWIPE_UP, XP_UI_SWIPE_DOWN, XP_UI_SWIPE_LEFT, XP_UI_SWIPE_RIGHT } XpUiSwipe;
typedef struct {
  uint32_t pressed, released, held, now_ms, held_ms;
  int16_t touch_x, touch_y;
  uint8_t touch_flags;
  int8_t swipe;
  uint16_t reserved;
  uint32_t action;
  int32_t value;
} XpUiInput;
// Rust screen policy; adapter only samples and consults this descriptor.
// Swipe interests use (1u << XpUiSwipe). Deadline arithmetic wraps in u32.
typedef struct {
  uint32_t pressed, released, held, held_after_ms, deadline_ms;
  uint8_t touch_flags, swipes, deadline_enabled, reserved;
} XpUiInterest;
uint8_t xp_ui_input_due(const XpUiInterest*, const XpUiInput*);
typedef struct {
  int32_t value;
  uint8_t kind, invalidate, reserved[2];
} XpUiEffect;
typedef struct {
  int32_t selected, top, visible, drawn, drawn_count, pending_scroll;
  int32_t active;
  uint32_t last_repeat;
  uint8_t follow, reserved[3];
  uint32_t navigation_revision;
} XpUiListState;
typedef struct {
  void* context;
  int32_t (*width)(void*, int32_t font, const uint8_t* text, uint16_t length, uint8_t style);
  int32_t (*line_height)(void*, int32_t font);
} XpUiMetrics;
typedef struct {
  XpUiRect area, screen;
  int16_t min_touch;
  int32_t font;
  int16_t row_height, row_gap, inset, padding, scroll_width;
  uint8_t radius, selection, scroll_left, bold;
} XpUiListStyle;
// XTC view resolves font/touch minima over these theme dimensions.
// list.row_height is the theme minimum; list.min_touch is derived.
typedef struct {
  XpUiRect screen, safe;
  XpUiListStyle list;
  int32_t title_font, hint_font;
  int16_t top_padding, header_height, spacing;
  uint8_t footer_style, touch;
} XpUiXtcLayout;
typedef struct {
  void* context;
  const uint8_t* (*text)(void*, uint32_t handle, uint16_t* length);
  void (*page_range)(void*, uint16_t index, uint32_t* start, uint32_t* end);
  uint16_t count;
  uint8_t present, reserved;
  uint32_t generation;
} XpUiResources;
typedef struct {
  XpUiCommand* commands;
  XpUiInteraction* hits;
  uint16_t command_capacity, hit_capacity;
} XpUiBuffer;
#define XP_UI_XTC_TITLE 0x80000001u
#define XP_UI_XTC_EMPTY 0x80000002u
#define XP_UI_XTC_FOOTER 0x80000010u

// Synchronous, serialized calls. Scene text and resources remain immutable;
// callbacks may not retain pointers, reenter UI, or change descriptors.
// Paint callbacks write pixels without a live Rust framebuffer loan.
typedef struct {
  void* context;
  void (*clear)(void*, const XpGlyphTarget*);
  void (*text)(void*, const XpGlyphTarget*, const XpUiCommand*, XpUiRect clip, const char* terminated_text);
  uint8_t (*resource_valid)(void*, uint32_t handle, uint32_t generation);
  void (*resource)(void*, const XpGlyphTarget*, const XpUiCommand*, XpUiRect clip);
} XpUiPaint;

uint8_t xp_ui_render(const XpUiScene* scene, const XpGlyphTarget* target, const XpUiPaint* paint,
                     const XpUiPaint* resources);
// Borrow the scene and bindings validated for this presentation while painting a new band.
uint8_t xp_ui_replay_band(const XpUiScene* scene, const XpGlyphTarget* target, const XpUiPaint* paint,
                          const XpUiPaint* resources);
// Layers may reuse local handles; each binds its own borrowed owner/services.
typedef struct {
  const XpUiScene* scene;
  const XpUiPaint* paint;
} XpUiLayer;
uint8_t xp_ui_render_layers(const XpUiLayer* layers, uint8_t count, const XpGlyphTarget*);
uint8_t xp_ui_hit(const XpUiScene* scene, int16_t x, int16_t y, uint16_t inputs, XpUiInteraction* out);
void xp_ui_list_publish(XpUiListState*, const XpUiListState* next, int32_t consumed_scroll);
XpUiInterest xp_ui_list_interest(const XpUiListState*, uint32_t now_ms);
#ifdef XP_APP_TEST
uint8_t xp_ui_list_init(XpUiListState*, const XpUiResources*, uint32_t page);
#endif
XpUiEffect xp_ui_list_update(XpUiListState*, const XpUiInput*, uint16_t count, uint8_t present);
uint8_t xp_ui_xtc_view(const XpUiListState*, const XpUiXtcLayout*, const XpUiMetrics*, const XpUiResources*,
                       const XpUiBuffer*, XpUiListState* next_state, XpUiScene*);

// Temporary native bridge for scene admission and command arena growth.
// Zero-initialized per-visit POD. Rust owners call the same typed core directly.
typedef struct {
  uint16_t suppressed_buttons;
  uint8_t failed;
  uint8_t suppressed_contact;
} XpUiSceneGate;
enum { XP_UI_SCENE_RETRY_QUEUED = 3 };
void xp_ui_scene_gate_reject(XpUiSceneGate* gate);
void xp_ui_scene_gate_reject_until_input(XpUiSceneGate* gate);
// Returns ready (1) or stale/repaint (0); stale publication is not rejection.
uint8_t xp_ui_scene_gate_publish(XpUiSceneGate* gate, uint8_t current);
// Bit 0: consume; bit 1: retry and run the screen-specific failed cancel rule.
uint8_t xp_ui_scene_gate_input(XpUiSceneGate* gate, const XpUiInput* input);
// List arenas only. Initial capacity and release/retain ordering stay at the caller.
// Returns zero on overflow or an unsatisfied bound; step is screen-specific.
uint16_t xp_ui_command_next_capacity(uint16_t current, uint16_t minimum, uint16_t step, uint16_t limit);

#ifdef __cplusplus
}
static_assert(sizeof(XpUiCommand) == 32);
static_assert(sizeof(XpUiInteraction) == 24);
#endif
