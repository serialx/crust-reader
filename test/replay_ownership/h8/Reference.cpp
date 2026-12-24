// Live list methods with controlled fonts, drawing commands and display completion.
#include <Memory.h>
#include <xp_font_registry.h>
#include <xp_ui.h>

#include <algorithm>
#include <cassert>
#include <climits>
#include <iostream>
#include <optional>
#include <span>
#include <sstream>

#include "../h4/Layout.h"
#include "ProgressWindow.h"
#include "themes/BaseTheme.h"

#define LOG_ERR(...) ((void)0)
#define LOG_INF(...) ((void)0)
constexpr int UI_12_FONT_ID = 12, bandRows = residentpanel::bandRows;
static std::string op, mode;
static int value;
static std::atomic<uint32_t> fontTableGeneration{1};
static std::ostringstream events;
static const char RAM[] = "R";
static bool esp_ptr_in_drom(const char* s) { return s != RAM; }

struct XpUiPlan {
  uint32_t id = 0;
  void draw(char kind, int n) {
    events << ' ' << kind << n;
    id = (id * 31 + kind) * 65537 + uint16_t(n);
  }
};
template <class T>
static auto slots(size_t n) {
  events << " slots" << n;
  if (n == 2 && mode == "oom") return std::unique_ptr<T>{};
  return makeUniqueNoThrow<T>(n);
}
XpUiPlan* xp_ui_plan_create(uint16_t, uint16_t, size_t budget) {
  events << " plan" << budget;
  if (budget < 16 || mode == "deny") return nullptr;
  return makeUniqueNoThrow<XpUiPlan>().release();
}
void xp_ui_plan_drop(XpUiPlan* p) { delete p; }
bool xp_ui_plan_ready(const XpUiPlan*) { return true; }
size_t xp_ui_plan_bytes(const XpUiPlan*) { return 16; }
uint32_t xp_ui_plan_signature(const XpUiPlan* p, uint32_t seed) { return (seed ^ p->id) * 16777619u; }
bool xp_ui_plan_replay(const XpUiPlan* p, const XpGlyphTarget* t) {
  if (mode == "paintFail" || (mode == "stripFail" && t->originY == 160)) return false;
  if (p->id) {
    for (unsigned i = 0; i < t->bufferLen; ++i) t->buffer[i] = t->buffer[i] * 31 + p->id;
  } else {
    memset(t->buffer, t->originY / bandRows, t->bufferLen);
    if (op == "outside") {
      events << " strip" << t->originY;
      if (t->originY == 80 && value >= 0) {
        assert(unsigned(value) < t->bufferLen);
        t->buffer[value] ^= 1;
      }
    }
  }
  return true;
}
bool xp_font_files_begin(const XpLoadedFonts*) {
  events << " begin";
  return true;
}
void xp_font_files_cancel(const XpLoadedFonts*) { events << " end"; }
bool xp_font_screen_pin_resident(const XpLoadedFonts*) {
  events << " pin";
  return true;
}
bool xp_font_screen_end(const XpLoadedFonts*) {
  events << " unpin";
  return true;
}
XpScreenPixels xp_font_screen_load_pixels(const XpLoadedFonts*, uint8_t pixels, XpUiPlan* plan) {
  events << " load" << int(pixels);
  if (!plan) return XP_FONT_SCREEN_FAILED;
  if (mode == "reload") return XP_FONT_SCREEN_RELOADED;
  return mode == "degraded" ? XP_FONT_SCREEN_DEGRADED : XP_FONT_SCREEN_BOUND;
}

class GfxRenderer {
 public:
  static constexpr int Portrait = 0;
  XpUiPlan* plan = nullptr;
  const PresentationSource* shown = nullptr;
  const auto* displayedSource() const { return shown; }
  const auto* presentationSource() const { return shown; }
  void publishPresentation(const PresentationSource* p) {
    assert(p == shown);
    events << " publish";
  }
  bool isSdCardFont(int) const { return mode != "resident"; }
  const auto& getFontMap() const { return *this; }
  const XpLoadedFonts* raw() const {
    static XpLoadedFonts fonts{};
    return &fonts;
  }
  struct RecordScope {
    GfxRenderer& r;
    RecordScope(GfxRenderer& r, XpUiPlan& p) : r(r) { r.plan = &p; }
    ~RecordScope() { r.plan = nullptr; }
  };
  struct Aligned {
    int x, y, w, h;
    bool valid;
  };
  Aligned alignedWindow(int x, int y, int w, int h) const { return {x, y, w, h, mode != "invalid"}; }
};
static GfxRenderer renderer;
static const Rect BOX{8, 80, 16, 2};
Rect BaseTheme::popupBounds(const GfxRenderer&, const char* s) {
  events << " measure" << s;
  return BOX;
}
void BaseTheme::paintPopup(const GfxRenderer& r, const char* s, const Rect&) { r.plan->draw(*s, 0); }
Rect BaseTheme::paintPopupProgress(const GfxRenderer& r, const Rect& b, int n) {
  events << " bar" << b.x << ',' << b.y << ',' << b.width << ',' << b.height;
  r.plan->draw('F', n);
  return b;
}
class OptionPopup {
 public:
  char key;
  void paintFrozen(GfxRenderer& r, int n) const { r.plan->draw(key, n); }
  void paintFrozenDialog(GfxRenderer&, int) const { abort(); }
  void publishGeometry() const { events << " geometry" << key; }
};
class SavedOptionDialog {
 public:
};
static const OptionPopup first{'O'}, second{'P'};
struct HalDisplay {
  using Controller = BoardConfig::DisplayController;
  struct DeferredBaseline;
  XpDisplaySource* installed = nullptr;
  auto getController() const { return BoardConfig::ACTIVE.displayController; }
  bool supportsProgressWindow() const { return BoardConfig::usesX4BandPath(); }
  void abandonResidentText() { events << " abandon"; }
  bool isInverted() const { return mode == "wire"; }
  bool setResidentTextSource(XpDisplaySource* s, bool = false) {
    events << (s ? " install" : " detach");
    if (s && mode == "refuse") return false;
    installed = s;
    return true;
  }
} display;
void xp_app_column_damage(void* history, uint8_t screen, const XpUiPlan* p, uint32_t seed, XpDisplayHomeWindow* w) {
  events << " window" << int(screen) << '/' << (history != nullptr) << '/' << (p ? p->id : 0) << '/' << seed;
  if (p && mode != "noHistory") *w = {7, 8, 1, 3};
}
struct RowCuts;
namespace freeink {
struct Icon;
}
struct StatusPreviewSample;
struct XpChapterCuts;
namespace MappedInputManager {
struct Labels;
}
#include "methods.inc"
using Frame = ListBandPresentation;
using Receipt = Frame::Receipt;
using Popup = Frame::Popup;
static Receipt receipt{};
void Frame::includeHeaderMetrics() { abort(); }
#include "../reference/PopupRecord.inc"
static GfxRenderer& popupRenderer(const RustRecording&) { return renderer; }
static void popupHeaderMetrics() { events << " header"; }

extern "C" bool h4_visit(const PresentationSource*, PresentationSource::Use, void*);
extern "C" bool h4_capture(const PresentationSource*, DetachedRows*, bool);
extern "C" void h4_take(DetachedRows* rows, void** owner, const DetachedRows::Operations** ops) {
  rows->take(*owner, *ops);
}

static void refresh(const GfxRenderer&) {
  auto& s = *display.installed;
  auto& f = *static_cast<Frame*>(s.ctx);
  events << " refresh" << f.homeSource.window.previous << '/' << (s.struct_size == sizeof(XpDisplayHomeSource));
  for (int y = residentpanel::first(); y >= 0 && y < residentpanel::height();
       y += residentpanel::forward() ? bandRows : -bandRows) {
    assert(!s.paint(s.ctx, s.scratch, y, std::min(bandRows, residentpanel::height() - y)));
    if (mode == "partial") break;
  }
  if (mode == "incomplete") f.complete = false;
}
static void visit(void* out, PresentationRows& rows) {
  events << " visit";
  auto& f = *static_cast<Frame*>(rows.owner);
  if (op == "read" || mode == "readFirst") {
    bool ok = rows.paintRows(f.strip(), 0, 1);
    events << " read" << ok;
    if (!ok || op == "read") {
      *static_cast<bool*>(out) = ok;
      return;
    }
  }
  auto b = BOX;
  b.x += mode == "x";
  b.y += mode == "y";
  b.width += mode == "width";
  b.height += mode == "height";
  const auto* widget = op == "O" ? &first : op == "P" ? &second : nullptr;
  const char* text = op == "A" ? "A" : op == "B" ? "B" : op == "R" ? RAM : nullptr;
  *static_cast<bool*>(out) = rows.popup(rows.owner, {text, b, value, refresh, widget});
  events << " checked" << int(f.checkedPopups) << " used" << f.planBytes();
  if (mode == "oom") {
    events << " kept" << (f.popupPlans && f.popupPlans[0] ? f.popupPlans[0]->id : 0);
  }
}
static std::unique_ptr<Frame> makeFrame() {
  auto f = makeUniqueNoThrow<Frame>(renderer, XpUiScene{}, mode == "invert");
  f->complete = true;
  f->listPlan.reset(makeUniqueNoThrow<XpUiPlan>().release());
  f->scratch = makeUniqueNoThrow<uint8_t[]>(residentpanel::bandBytes());
  f->fontGeneration = fontTableGeneration;
  f->wireInverted = display.isInverted();
  f->target.orientation = mode == "rotated";
  if (mode == "settings") f->popupUnderlay = Frame::PopupUnderlay::Settings;
  if (mode == "bookmarks") f->popupUnderlay = Frame::PopupUnderlay::Bookmarks;
  // Two 16-byte plans and the old and new arrays cost 88 bytes on this host.
  if (mode == "exact" || mode == "over") f->accountUnderlay(24576 - 88 + (mode == "over"));
  return f;
}
static bool replayHome(void*, PresentationSource::Use use, void* ctx, DetachedRows* out, bool) {
  auto f = makeFrame();
  f->replay(receipt, mode != "private");
  if (mode != "unchecked" && !f->reproducesOriginal()) return false;
  return Frame::deliver(std::move(f), use, ctx, out);
}
static bool restorePopupUnderlay(GfxRenderer&, const PresentationSource*) {
  assert(receipt.popups[0].kind == Popup::Kind::Empty && receipt.popups[1].kind == Popup::Kind::Empty);
  events << " restore";
  return mode != "fail";
}
#include "rollback.inc"

static bool run() {
  using Screen = Frame::WindowScreen;
  using Controller = BoardConfig::DisplayController;
  if (op == "reset") {
    BoardConfig::ACTIVE = mode == "x4" ? decltype(BoardConfig::ACTIVE){800, 480, Controller::UC8279}
                                       : decltype(BoardConfig::ACTIVE){
                                             792, 528, mode == "pixel" ? Controller::UC8279d : Controller::UC8253};
    receipt = {};
    receipt.source = {&renderer, replayHome};
    renderer.shown = &receipt.source;
    receipt.listWindows = value;
    auto f = makeFrame();
    receipt.operationDigest = f->operationSignature(receipt.pixelDigest);
    if (!receipt.operationDigest) {
      for (int y = residentpanel::first(); y >= 0; y -= bandRows) {
        int n = std::min(bandRows, residentpanel::height() - y);
        receipt.pixelDigest = digest(receipt.pixelDigest, f->preparedBand(y, n), n * residentpanel::stride());
      }
    }
    return true;
  }
  if (op == "clear") {
    xp_native_home_restore_cover_underlay(mode == "wrong" ? nullptr : &receipt);
    return true;
  }
  if (op == "outside") {
    auto f = makeFrame();
    if (mode == "popup") f->popupCount = 1;
    if (mode != "unrecorded") f->record(receipt);
    renderer.shown = mode == "wrong" ? nullptr : &receipt.source;
    auto previous = Frame::previousProgress(renderer, receipt);
    return f->progressWindow({8, 80, 16, 2}, previous);
  }
  if (op == "bar") {
    auto f = makeFrame();
    Rect b{17, 18, 91, 23};
    Popup entries[2]{};
    entries[0].kind = Popup::Kind::Progress;
    entries[0].progressBounds = &b;
    entries[0].value = value;
    entries[1].kind = Popup::Kind::Message;
    entries[1].message = "B";
    if (!f->reservePopupPlans(1)) return false;
    f->popupPlans[0].reset(
        recordPopups(renderer, entries, 2, 24 * 1024 - f->planBytes(), f->fontGeneration, f->popupUnderlay, true));
    f->popupCount = 1;
    return f->popupPlans[0] != nullptr;
  }
  if (op == "window") {
    auto f = makeFrame();
    f->record(receipt);
    if (mode == "home") {
      f->homeWindow(&receipt);
    } else if (mode == "direct") {
      XpUiPlan toolbar{42};
      f->setWindow(Screen::Toolbar, &receipt, &toolbar);
    } else if (mode == "actions" || mode == "dialog" || mode == "raster") {
      auto actions = makeFrame();
      Popup labels[2]{};
      for (auto& label : labels) {
        label.kind = Popup::Kind::Message;
        label.message = "A";
      }
      labels[1].message = "B";
      for (auto& label : labels) assert(actions->capturePopup(label, actions->popupCount++));
      f->raster = [](void*, const XpGlyphTarget&) { return true; };
      f->rasterOwner = actions.get();
      f->hasActionUnderlay = true;
      f->listPlan->id = 42;
      if (mode == "dialog") {
        Popup dialog{};
        dialog.kind = Popup::Kind::Options;
        dialog.options = &first;
        dialog.value = 3;
        assert(f->capturePopup(dialog, 0));
        f->popupCount = 1;
      }
      f->listWindow(mode == "raster" ? Screen::List : Screen::Toolbar, &receipt);
    } else {
      f->listWindow(mode == "underlay" ? Screen::PopupUnderlay : Screen::List, &receipt);
    }
    events << " home" << f->homePlanSignature();
    return true;
  }
  if (mode == "bad") receipt.popupOrOutsideDigest ^= 1;
  if (mode == "stale") receipt.pixelDigest ^= 1;
  if (op == "detach") {
    DetachedRows rows;
    bool ok = h4_capture(&receipt.source, &rows, false);
    if (ok) events << " frozen" << rows.planBytes() << '/' << int(*rows.band(0, 1));
    return ok;
  }
  bool ok = false;
  return h4_visit(&receipt.source, visit, &ok) && ok;
}
int main() {
  while (std::cin >> op >> value >> mode) {
    events.str("");
    bool ok = run();
    std::cout << op << ' ' << value << ' ' << mode << events.str() << " -> " << ok;
    for (const auto& p : receipt.popups) {
      char key = p.kind == Popup::Kind::Message ? *p.message : p.kind == Popup::Kind::Options ? p.options->key : '-';
      std::cout << ' ' << key << p.value;
    }
    std::cout << ' ' << receipt.pixelDigest << ' ' << receipt.popupOrOutsideDigest << ' ' << receipt.listWindows
              << '\n';
  }
}
