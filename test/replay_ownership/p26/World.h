#pragma once

// One scripted world serves the native functions and the Rust recipe. Every physical call is
// traced, and everything a receipt can point to lives in `space`, so 4-byte handles give both
// sides the layout of the C3.
#include <PresentationSource.h>
#include <xp_font_registry.h>
#include <xp_ui.h>
#include <xp_ui_reader_chrome.h>

#include <atomic>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <iterator>
#include <memory>
#include <new>
#include <sstream>
#include <string>
#include <vector>

#define CHECK(expr)                                      \
  do {                                                   \
    if (!(expr)) {                                       \
      std::fprintf(stderr, "%d: %s\n", __LINE__, #expr); \
      std::abort();                                      \
    }                                                    \
  } while (false)

alignas(16) inline uint8_t space[1 << 16];
inline std::ostringstream trace;

template <class T>
struct Ptr32 {
  uint32_t offset;
  Ptr32() = default;
  Ptr32(T* p) : offset(0) {
    if (!p) return;
    const auto at = reinterpret_cast<uintptr_t>(p) - reinterpret_cast<uintptr_t>(space);
    CHECK(at < sizeof(space));
    offset = at + 1;
  }
  operator T*() const {
    return offset ? reinterpret_cast<T*>(reinterpret_cast<uintptr_t>(space) + offset - 1) : nullptr;
  }
};

// Which physical step fails, and when. A mask holds one bit per attempt or call.
struct Script {
  uint32_t deny = 0;  // allocation number, from 1
  uint32_t load = XP_FONT_SCREEN_BOUND;
  uint32_t scan = 1, pin = 1, end = 1, metrics = 1;
  uint32_t sceneFail = 0;  // attempt mask
  uint32_t planFail = 0;   // attempt mask
  uint32_t bump = 0;       // Bump bits
  uint32_t lease = 0;      // failed font identity calls
  uint32_t faces = 0;      // salt of the registered faces
  uint32_t image = 0;
  uint32_t orientation = 1;
  uint32_t pending = 0;
  uint32_t open = 1;  // 0: no dialog open, 1: the saved one, 2: another one
  uint32_t selection = 3;
  uint32_t reads = 1;    // 0: the title visitor does not run, 1: it runs, 2: it gets null
  uint32_t actions = 0;  // number of messages
  uint32_t page = 1;     // the page can be rebuilt
  uint32_t budget = 20000;
  uint32_t staged = 0;
};
enum Bump { InScan = 1, InScene = 2, InLoad = 4, InPin = 8, InRetryScene = 16, InEnd = 32 };
inline Script script;
inline unsigned allocations, attempts, identities, livePlans;
inline std::atomic<uint32_t> fontTableGeneration;
inline void play(const Script& next) {
  script = next;
  allocations = attempts = identities = 0;
}
inline const char* bookTitle;

struct XpUiPlan {
  unsigned attempt;
};
class OptionPopup {
 public:
  int id;
  int currentSelection() const {
    trace << " selection";
    return script.selection;
  }
  void paintFrozenDialog(GfxRenderer&, int selection) const;
};
inline OptionPopup* popupAt(int i) { return reinterpret_cast<OptionPopup*>(space + 64) + i; }

inline void bump(Bump at) {
  if (script.bump & at) ++fontTableGeneration;
}
inline bool allocate(const char* what, size_t bytes) {
  trace << ' ' << what;
  if (bytes) trace << ' ' << bytes;
  if (++allocations != script.deny) return true;
  trace << " denied";
  return false;
}

extern "C" {
XpUiPlan* xp_ui_plan_create(uint16_t w, uint16_t h, size_t budget) {
  CHECK(w == residentpanel::width() && h == residentpanel::height());
  if (!allocate("plan", budget)) return nullptr;
  ++livePlans;
  return new XpUiPlan{attempts++};
}
void xp_ui_plan_drop(XpUiPlan* plan) {
  if (!plan) return;
  trace << " drop" << plan->attempt;
  --livePlans;
  delete plan;
}
bool xp_ui_plan_ready(const XpUiPlan* plan) {
  trace << " ready";
  return !(script.planFail >> plan->attempt & 1);
}
bool xp_font_files_begin(const XpLoadedFonts*) {
  trace << " files";
  return script.metrics;
}
void xp_font_files_cancel(const XpLoadedFonts*) { trace << " cancel"; }
bool xp_font_screen_page_pixels(const XpLoadedFonts*, int32_t font, const char* text, uint8_t styles) {
  trace << " measure " << font << " '" << text << "' " << int(styles);
  return true;
}
bool xp_font_screen_scan_pixels(const XpLoadedFonts*) {
  trace << " scan";
  bump(InScan);
  return script.scan;
}
bool xp_font_screen_pin_resident(const XpLoadedFonts*) {
  trace << " pin";
  bump(InPin);
  return script.pin;
}
bool xp_font_screen_end(const XpLoadedFonts*) {
  trace << " end";
  bump(InEnd);
  return script.end;
}
XpScreenPixels xp_font_screen_load_pixels(const XpLoadedFonts*, uint8_t mode, XpUiPlan* plan) {
  trace << " load " << int(mode) << (plan ? " lent" : " null");
  bump(InLoad);
  return plan ? XpScreenPixels(script.load) : XP_FONT_SCREEN_FAILED;
}
uint32_t xp_crc32(const uint8_t* data, size_t length) {
  uint32_t crc = ~0u;
  for (size_t i = 0; i < length; ++i) {
    crc ^= data[i];
    for (int bit = 0; bit < 8; ++bit) crc = crc >> 1 ^ (crc & 1 ? 0xedb88320u : 0);
  }
  return ~crc;
}
bool xp_epub_toolbar_font_identity(void* reader, const XpUiScene* scene, const int32_t* extra, size_t count,
                                   uint32_t* identity) {
  CHECK(reader == space + 16);
  trace << " fonts";
  uint32_t hash = 2166136261u ^ script.faces;
  auto include = [&](int32_t font) {
    trace << ' ' << font;
    hash = (hash ^ uint32_t(font)) * 16777619;
  };
  for (unsigned i = 0; i < scene->command_count; ++i)
    if (scene->commands[i].kind == XP_UI_TEXT_HANDLE) include(scene->commands[i].font);
  trace << " +";
  for (size_t i = 0; i < count; ++i) include(extra[i]);
  if (script.lease >> identities++ & 1) return false;
  *identity = hash;
  return true;
}
const OptionPopup* xp_epub_toolbar_popup(void* reader) {
  CHECK(reader == space + 16);
  trace << " popup";
  return script.open ? popupAt(script.open - 1) : nullptr;
}
bool xp_epub_toolbar_visit_title(void* reader, void* context, bool (*visit)(void*, const char*)) {
  CHECK(reader == space + 16);
  trace << " title";
  return script.reads && visit(context, script.reads == 1 ? bookTitle : nullptr);
}
}

// The live bindings of the Rust toolbar painter.
struct Labels {
  const char* rows[8]{};
  const char* title = nullptr;
  const char* progress = nullptr;
  const char* header = nullptr;
  const char* page = nullptr;
};
struct Drawing {
  Labels labels;
  uint8_t* spare;
  size_t bytes;
};
extern "C" inline uint8_t* xp_epub_toolbar_spare(void* drawing, size_t* bytes, const void** labels) {
  auto& d = *static_cast<Drawing*>(drawing);
  *bytes = d.bytes;
  *labels = &d.labels;
  return d.spare;
}
extern "C" inline const char* xp_epub_toolbar_text(const void* raw, uint32_t handle) {
  const auto& l = *static_cast<const Labels*>(raw);
  switch (handle) {
    case XP_UI_READER_TITLE:
      return l.title;
    case XP_UI_READER_PROGRESS:
      return l.progress;
    case XP_UI_READER_HEADER:
      return l.header;
    case XP_UI_READER_PANEL_PAGE:
      return l.page;
  }
  return handle && handle <= std::size(l.rows) ? l.rows[handle - 1] : nullptr;
}

inline void traceCommand(const XpUiCommand& c) {
  trace << " [" << c.rect.x << ' ' << c.rect.y << ' ' << c.rect.w << ' ' << c.rect.h << " r" << std::hex << c.resource
        << std::dec << " g" << c.generation << " f" << c.font << " t" << c.text_start << ',' << c.text_len << " k"
        << int(c.kind);
  for (auto v : {c.paint, c.radius, c.width, c.style, c.align, c.max_lines, c.corners}) trace << ' ' << int(v);
  trace << ']';
}
extern "C" inline void p26_text(const XpUiCommand* c, const char* label) {
  trace << " text " << c->resource % 256 << ' ' << (label ? label : "(null)");
}
extern "C" inline void p26_icon(uint32_t icon) { trace << " icon " << std::hex << icon << std::dec; }
extern "C" inline void p26_scope(bool resources) { trace << (resources ? " <scene" : " <layer"); }
extern "C" inline void p26_unscope() { trace << " >"; }
extern "C" inline void p26_dialog(const OptionPopup* dialog, int selection) {
  trace << " dialog " << dialog - popupAt(0) << ' ' << selection;
}
extern "C" inline void p26_message(const char* message) { trace << " message " << message; }
extern "C" inline void p26_progress(const char* message, uint8_t value) {
  trace << " progress " << message << ' ' << int(value);
}

// Like the plan's scene walk, refuse a handle its owner does not accept.
extern "C" inline bool p26_scene(XpUiPlan* plan, const XpUiScene* scene, const XpUiRecorder* recorder) {
  CHECK(scene->refresh == XP_UI_NONE);
  bool ok = true;
  for (unsigned i = 0; ok && i < scene->command_count; ++i) {
    const auto& c = scene->commands[i];
    traceCommand(c);
    if (c.kind == XP_UI_BITMAP || c.kind == XP_UI_TEXT_HANDLE)
      ok = recorder->valid(recorder->context, c.resource, c.generation) &&
           recorder->resource(recorder->context, plan, &c, c.rect, nullptr, 0);
  }
  bump(plan->attempt % 2 ? InRetryScene : InScene);
  return ok && !(script.sceneFail >> plan->attempt & 1);
}
