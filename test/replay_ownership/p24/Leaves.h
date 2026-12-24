// The display and the shipping popup entry of row 24.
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
bool esp_ptr_in_drom(const char*) { return true; }
// The recorder of app/scene/overlay.rs over the plans of this harness. The viewer has labels only.
extern "C" XpUiPlan* xp_popup_record(const RustRecording* request) {
  const auto& popup = *request->entry;
  CHECK(popup.kind == ListBandPresentation::Popup::Kind::Message);
  const auto* fonts = renderer.getFontMap().raw();
  std::unique_ptr<XpUiPlan> plan(xp_ui_plan_create(residentpanel::width(), residentpanel::height(), request->budget));
  if (!plan || !xp_font_screen_pin_resident(fonts)) return nullptr;
  const auto generation = fontTableGeneration.load(std::memory_order_acquire);
  {
    GfxRenderer::RecordScope record(renderer, *plan);
    const auto bounds = BaseTheme::popupBounds(renderer, popup.message);
    BaseTheme::paintPopup(renderer, popup.message, bounds);
    if (popup.value != INT16_MIN) BaseTheme::paintPopupProgress(renderer, bounds, popup.value);
  }
  if (!xp_font_screen_end(fonts) || generation != fontTableGeneration.load(std::memory_order_acquire)) return nullptr;
  return plan.release();
}
// The entry of the popup layer for a source that keeps its frame. popup/Sources.cpp runs the shipping text.
extern "C" bool xp_popup_submit(const PopupRequest* request, const PresentationSource* provided, bool canvas) {
  const auto* source = provided ? provided : renderer.presentationSource();
  struct Update {
    const PopupRequest& request;
    bool drawn;
  } update{*request, false};
  if (source && !canvas && (provided || !OwnedPresentation::from(renderer.displayedSource())))
    source->withPresentationRows(
        [](void* raw, PresentationRows& rows) {
          auto& update = *static_cast<Update*>(raw);
          update.drawn = rows.popup && rows.popup(rows.owner, update.request);
        },
        &update);
  if (update.drawn || provided) return update.drawn;
  trace << " transient";
  return true;
}
static bool restorePopupUnderlay(GfxRenderer&, const PresentationSource*) { abort(); }
static void fast(const GfxRenderer& renderer) { renderer.displayBuffer(HalDisplay::FAST_REFRESH); }

extern "C" {
void p23_bounds(const char* text, int32_t* out) {
  const auto box = BaseTheme::popupBounds(renderer, text);
  out[0] = box.x, out[1] = box.y, out[2] = box.width, out[3] = box.height;
}
void p23_fast(void*) { fast(renderer); }
void p23_notice(const char* text, int32_t progress) {
  // A progress update must carry the box of the message on the screen.
  const auto shown = BaseTheme::popupBounds(renderer, progress > 50 ? "Loading" : "Note");
  const auto box = text ? BaseTheme::popupBounds(renderer, text) : shown;
  const PopupRequest request{text, box, progress, fast};
  xp_popup_submit(&request, nullptr, false);
  trace << " box " << box.x << ' ' << box.width;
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
// Row 25 keeps this entry for the viewer: a null layout, the heading, the file name and the button.
void* xp_native_dialog_begin(void* layout, const char* heading, const char* name, uint8_t selection) {
  CHECK(!layout && !strcmp(heading, "Set?"));
  trace << " dialog " << name << ' ' << int(selection);
  uint32_t body = selection;
  for (const char* s = name; *s; ++s) body = hash(body, *s);
  auto frame = makeUniqueNoThrow<ListBandPresentation>(renderer, *textScene(body | 1));
  const auto stamp = [](void* p, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip) {
    return frame.stamp(stampText, p, c, clip);
  };
  if (!frame || !frame->prepare({nullptr, nullptr, nullptr, known, stampText}, stamp)) return nullptr;
  return frame.release();
}
bool xp_native_viewer_prepare(size_t operation, void* operands) { return viewer::prepare(operands, operation); }
