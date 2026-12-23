// The display, the shipping popup entry and the two native sides of row 24.
// Read the installed source like the panel driver does, or like a driver with one fault.
static void upload(uint8_t kind) {
  auto* s = display.source;
  const int height = residentpanel::height(), stride = residentpanel::stride();
  CHECK(s->rows == residentpanel::bandRows && s->width == residentpanel::width());
  CHECK(s->capacity == uint32_t(residentpanel::bandBytes()));
  const bool planes = s->struct_size == sizeof(XpDisplayPlaneSource);
  CHECK(planes || s->struct_size == sizeof(XpDisplaySource));
  // Script 1 to 6 are requests, 7 is a key press and 8 moves the popup box. Tens skip updates.
  const uint32_t fault = counts.upload++ == script.feed / 10 ? script.feed % 10 : 0;
  const int last = residentpanel::lastBandStart(height), first = residentpanel::first();
  if (fault && fault < 7) {
    struct Request {
      int dest, y, rows;
    } const requests[] = {{1, first, residentpanel::firstRows()},
                          {0, first, 0},
                          {0, 0, residentpanel::bandRows + 1},
                          {0, height - 1, 2},
                          {0, first ? 0 : last, residentpanel::firstRows()},
                          {0, first, residentpanel::firstRows() - 1 + int(counts.upload > 1)}};
    const auto& w = requests[fault - 1];
    const auto status = s->paint(s->ctx, s->scratch + w.dest, w.y, w.rows);
    trace << " request" << fault << '=' << status;
    if (status != XP_DISPLAY_OK) return;
    trace << '#' << int(s->scratch[0]) << ',' << int(s->scratch[w.rows * stride - 1]);
  }
  // Only the UC8179 asks for planes by number. It paints them side by side in one strip.
  const bool named =
      planes && BoardConfig::ACTIVE.displayController == BoardConfig::DisplayController::UC8179 && kind > 1;
  unsigned bands = 0;
  panel(named ? "planes" : "panel", [&](uint8_t* out, int y, int rows) {
    if (y == 37) return memset(out, 0, rows * stride) != nullptr;
    if (fault == 7 && ++bands == 3) return false;  // the key press interrupts the transfer
    if (!named) {
      if (s->paint(s->ctx, s->scratch, y, rows) != XP_DISPLAY_OK) return false;
      memcpy(out, s->scratch, rows * stride);
      return true;
    }
    const auto* source = reinterpret_cast<XpDisplayPlaneSource*>(s);
    const int half = rows / 2;
    for (int part = 0; part < 2; ++part) {
      auto* dest = s->scratch + part * half * stride;
      const uint8_t plane = kind < 4 || kind == 7 ? 0 : kind == 4 ? 1 + part : 2 - part;
      if (source->paint_plane(s->ctx, dest, y + part * half, half, plane) != XP_DISPLAY_OK) return false;
    }
    memcpy(out, s->scratch, rows * stride);
    return true;
  });
}
// Every panel update forgets the displayed source, then reads the installed one.
void p23_refresh(uint8_t kind, uint8_t mode) {
  trace << " refresh " << int(kind) << ' ' << int(mode);
  if (kind < 4 || kind == 6) renderer.publishPresentation(nullptr);
  // Only the gray display (6) sends no pixels. Cleanup (7) restores the black and white plane.
  if (display.source && kind != 6) upload(kind);
}
}  // extern "C"
void GfxRenderer::displayBuffer(int mode) const {
  CHECK(mode == HalDisplay::FAST_REFRESH);
  p23_refresh(0, 0);
}

struct RenderLock {
  enum class Mode { Try };
  explicit RenderLock(Mode) {}
  static bool heldByCaller() { return true; }
  bool ownsLock() const { return true; }
};
static bool presentTransientPopup(GfxRenderer&, const PopupRequest&) {
  trace << " transient";
  return true;
}
static bool restorePopupUnderlay(GfxRenderer&, const PresentationSource*) { abort(); }
bool ListBandPresentation::showWhitePopup(GfxRenderer&, const PopupRequest&) { abort(); }
#include "popup.inc"
#include "switched.inc"

extern "C" {
void p23_notice(const char* text, int32_t progress) {
  // A progress update must carry the box of the message on the screen.
  const auto shown = BaseTheme::popupBounds(renderer, progress > 50 ? "Loading" : "Note");
  XpUiRect box{int16_t(shown.x), int16_t(shown.y), int16_t(shown.width), int16_t(shown.height)};
  xp_native_popup_band(reinterpret_cast<const uint8_t*>(text), &box, progress, false, nullptr);
  trace << " box " << box.x << ' ' << box.w;
}
static uint8_t known(void*, uint32_t handle, uint32_t generation) { return handle && generation == 1; }
static void stampText(void* context, const XpGlyphTarget*, const XpUiCommand* c, XpUiRect) {
  trace << " text " << c->resource;
  renderer.plan->draw('T', c->resource + reinterpret_cast<uintptr_t>(context));
}
static const XpUiScene* textScene(uint32_t resource) {
  static XpUiCommand commands[2];
  static XpUiScene scene;
  commands[0] = {}, commands[1] = {};
  commands[0].kind = XP_UI_CLEAR;
  commands[1].kind = XP_UI_BITMAP;
  commands[1].resource = resource;
  commands[1].generation = 1;
  scene = {};
  scene.commands = commands;
  scene.command_count = 2;
  return &scene;
}
const XpUiScene* p24_scene(uint16_t id, uint8_t flags) { return textScene(100 + id * 8 + flags); }
const XpUiPaint* p24_paint() {
  static const XpUiPaint paint{reinterpret_cast<void*>(3), nullptr, nullptr, known, stampText};
  return &paint;
}
// Row 25 keeps this entry for the viewer: a null layout, the file name and the button.
void* xp_native_dialog_begin(void* layout, void* name, uint8_t selection) {
  CHECK(!layout);
  trace << " dialog " << static_cast<const char*>(name) << ' ' << int(selection);
  uint32_t body = selection;
  for (const char* s = static_cast<const char*>(name); *s; ++s) body = hash(body, *s);
  auto frame = makeUniqueNoThrow<ListBandPresentation>(renderer, *textScene(body | 1));
  const auto stamp = [](void* p, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip) {
    return frame.stamp(stampText, p, c, clip);
  };
  if (!frame || !frame->prepare({nullptr, nullptr, nullptr, known, stampText}, stamp, true)) return nullptr;
  return frame.release();
}
void* xp_native_simple_band_prepare(int, const void*, size_t operation, const void*, const void*, void* operands) {
  return (switched ? viewer_switched::prepare : viewer::prepare)(operands, operation) ? operands : nullptr;
}

// The services of passes.rs.
bool p24_install(XpDisplaySource* source) { return display.setResidentTextSource(source); }
void p24_abandon() { display.abandonResidentText(); }
bool p24_x4() { return BoardConfig::usesX4BandPath(); }
bool p24_raster(ViewerPage* page, const XpGlyphTarget* target, uint8_t pass) {
  return ViewerPage::raster(page, *target, pass);
}
void p24_panel(int32_t* out) {
  const int values[] = {residentpanel::width(), residentpanel::height(), residentpanel::first(),
                        residentpanel::firstRows()};
  std::copy(std::begin(values), std::end(values), out);
}
