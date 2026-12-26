#include <HalStorage.h>
#include <I18n.h>
#include <Memory.h>
#include <esp_rom_crc.h>

#include "UpdateCanvas.h"
#include "components/UIScale.h"
#include "components/UITheme.h"
#include "components/UiAppHelpers.h"
#include "fontIds.h"

extern GfxRenderer renderer;
extern MappedInputManager mappedInputManager;
namespace fui = freeink::ui;

UpdateCanvas::UpdateCanvas(const char* title, GfxRenderer& r, MappedInputManager& input)
    : name(title), renderer(r), mappedInput(input) {}

UpdateCanvas::ResourceLock::ResourceLock(UpdateCanvas& owner) : mutex(owner.resourceMutex) {
  xSemaphoreTakeRecursive(mutex, portMAX_DELAY);
}
UpdateCanvas::ResourceLock::~ResourceLock() { xSemaphoreGiveRecursive(mutex); }
UpdateCanvas::~UpdateCanvas() { vSemaphoreDelete(resourceMutex); }
void UpdateCanvas::forget() {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  auto* source = renderer.presentationSource();
  if (source && source->owner == this) renderer.forgetPresentation(source);
#endif
}
bool UpdateCanvas::reserve(uint16_t count) {
  if (count <= capacity) return true;
  if (count > 128) return false;
  auto replacement = makeUniqueNoThrow<XpUiCommand[]>(count);
  if (!replacement) {
    LOG_ERR("RUI", "Cannot allocate %u update command bytes", unsigned(count * sizeof(XpUiCommand)));
    return false;
  }
  commands = std::move(replacement);
  capacity = count;
  return true;
}
void UpdateCanvas::layout(XpUiUpdateLayout& layout, uint32_t percentage) {
  snprintf(percentText, sizeof(percentText), "%d%%", static_cast<int32_t>(percentage));
  const auto& m = UITheme::getInstance().getMetrics();
  const auto fonts = uiScaleSpec();
  int top, right, bottom, left;
  renderer.getOrientedViewableTRBL(&top, &right, &bottom, &left);
  layout = {};
  auto& l = layout.list;
  auto& style = l.list;
  style.screen = {0, 0, int16_t(renderer.getScreenWidth()), int16_t(renderer.getScreenHeight())};
  style.area = {int16_t(left), int16_t(top), int16_t(renderer.getScreenWidth() - left - right),
                int16_t(renderer.getScreenHeight() - top - bottom)};
  style.font = fonts.bodyFontId;
  style.row_height = mappedInput.hasTouch() ? 0 : m.listRowHeight;
  style.row_gap = m.listRowGap;
  style.inset = m.listInset;
  style.padding = m.listSidePadding;
  style.scroll_width = m.listScrollWidth;
  style.radius = m.listRowRadius;
  style.selection = m.listSelectionStyle;
  style.scroll_left = m.listScrollSide;
  style.bold = m.listTitleBold;
  l.small_font = fonts.smallFontId;
  l.help_font = UI_10_FONT_ID;
  l.top_padding = m.topPadding;
  l.header_height = m.headerHeight;
  l.hints_height = m.buttonHintsHeight;
  l.spacing = m.verticalSpacing;
  l.side_padding = m.contentSidePadding;
  l.touch = mappedInput.hasTouch();
  layout.progress_height = m.progressBarHeight;
  layout.popup_padding = m.optionPopupInnerPadding;
  layout.popup_gap = m.optionPopupItemSpacing;
  layout.popup_side_margin = m.optionPopupDialogSideMargin;
  layout.selection_padding = m.optionPopupSelectionVPadding;
  layout.popup_radius = m.popupCornerRadius;
  layout.popup_border = m.popupFrameThickness;
}
void UpdateCanvas::clearManifest() {
  ResourceLock resources(*this);
  // Swap rather than clear: clear() keeps the capacity, and this runs to hand
  // the heap back while the error screen is up. Reverse allocation order.
  std::vector<int>().swap(filteredIndices_);
  std::vector<ManifestFamily>().swap(families_);
  std::vector<StrRef>().swap(scriptGroupLabels_);
  files_.reset();

  stringArena_.reset();
}

// Standard CRC32 matching zlib/Python zlib.crc32().
bool UpdateCanvas::computeFileCrc32(const char* path, uint32_t& outCrc) {
  HalFile f;
  if (!Storage.openFileForRead("FONT", path, f)) {
    return false;
  }
  constexpr size_t BUF_SIZE = 128;
  uint8_t buf[BUF_SIZE];
  uint32_t crc = 0;
  while (f.available()) {
    const int n = f.read(buf, BUF_SIZE);
    if (n <= 0) break;
    crc = esp_rom_crc32_le(crc, buf, static_cast<uint32_t>(n));
  }
  outCrc = crc;
  return true;
}

bool UpdateCanvas::row(uint16_t index, XpUiSettingsRow& out) const {
  if (index >= rowItems_.size()) return false;
  const auto& value = rowItems_[index];
  out = {value.label, value.subtitle, value.value, 0, 0, 0, 1, 0};
  return true;
}
void UpdateCanvas::setFamilyStatus(ManifestFamily& family, bool installed, bool update) {
  ResourceLock resources(*this);
  family.installed = installed;
  family.hasUpdate = update;
  rowsDirty_ = true;
}
void UpdateCanvas::releaseText() { std::string().swap(statusText); }

// Compatibility surface for UpdateStorage. Vectors and the SDK mutex stay
// here. Selection, filtering and row content use the same Rust list.
struct UpdateList {
  const UpdateCanvas::ManifestFamily* families;
  size_t count;
  const int* visible;
  size_t length;
};
static UpdateList list(const UpdateCanvas& c) {
  return {c.families_.data(), c.families_.size(), c.filteredIndices_.data(), c.filteredIndices_.size()};
}
extern "C" {
int xp_font_list_count(UpdateList);
int xp_font_list_family(UpdateList, int);
bool xp_font_list_missing(UpdateList, int);
bool xp_font_list_newer(UpdateList, int);
size_t xp_font_filter(const UpdateCanvas::ManifestFamily*, size_t, int, int*);
}
int UpdateCanvas::listItemCount() const { return xp_font_list_count(list(*this)); }
int UpdateCanvas::familyIndexFromList(int i) const { return xp_font_list_family(list(*this), i); }
bool UpdateCanvas::isDownloadAllRow(int i) const { return xp_font_list_missing(list(*this), i); }
bool UpdateCanvas::isUpdateAllRow(int i) const { return xp_font_list_newer(list(*this), i); }
void UpdateCanvas::buildFilteredIndices(int group) {
  ResourceLock resources(*this);
  filteredIndices_.clear();
  filteredIndices_.reserve(families_.size());
  filteredIndices_.resize(families_.size());
  filteredIndices_.resize(xp_font_filter(families_.data(), families_.size(), group, filteredIndices_.data()));
}

struct UpdateView {
  UpdateList list;
  const uint32_t* groups;
  size_t groupCount;
  const char* arena;
  const char* const* labels;
  const XpUiUpdateState* state;
  int selected, rows;
};
extern "C" {
int* xp_update_resize(UpdateCanvas* c, size_t count) {
  c->filteredIndices_.resize(count);
  c->rowsDirty_ = true;
  return c->filteredIndices_.data();
}
void xp_update_view(const UpdateCanvas* c, UpdateView* v) {
  *v = {list(*c),     c->scriptGroupLabels_.data(), c->scriptGroupLabels_.size(), c->stringArena_.get(), c->labels,
        &c->painting, c->paintedSelectedIndex(),    c->paintedRowCount()};
}
bool xp_update_begin(UpdateCanvas* c, const XpUiUpdateState* s, bool listPhase) {
  c->painting = *s;
  c->forget();
  c->region = {};
  ::new (&c->next) XpUiUpdateFeedback{};
  if (s->kind != XP_UI_UPDATE_FONTS) return false;
  bool rebuild = listPhase && (c->rowsDirty_.exchange(false) || c->cachedPhase != s->phase);
  c->cachedPhase = s->phase;
  return rebuild;
}
void xp_update_reset_rows(UpdateCanvas* c, size_t n) {
  c->rowLabels_.assign(n, std::string());
  c->rowItems_.clear();
  c->rowItems_.reserve(n);
}
void xp_update_add_row(UpdateCanvas* c, const char* label, const char* subtitle, const char* value) {
  fui::ListItem item;
  item.label = label;
  if (subtitle) item.subtitle = subtitle;
  if (value) item.value = value;
  item.actionValue = static_cast<int16_t>(c->rowItems_.size());
  c->rowItems_.push_back(item);
}
const char* xp_update_count_text(UpdateCanvas* c, int count) {
  auto& text = c->rowLabels_[c->rowItems_.size()];
  text = std::to_string(count);
  return text.c_str();
}
const char* xp_update_size_text(UpdateCanvas* c, const char* label, const char* format, size_t bytes, size_t divisor) {
  char buf[32];
  if (divisor)
    snprintf(buf, sizeof(buf), format, static_cast<double>(bytes) / divisor);
  else
    snprintf(buf, sizeof(buf), format, bytes);
  auto& text = c->rowLabels_[c->rowItems_.size()];
  text = std::string(label) + " (" + std::string(buf) + ")";
  return text.c_str();
}
void xp_update_versions(UpdateCanvas* c, const char* current, const char* next) {
  if (c->currentVersion.empty()) {
    c->currentVersion = std::string(current) + CROSSPOINT_VERSION;
    c->newVersion = std::string(next) + (c->latest ? c->latest : c->updater.getLatestVersion().c_str());
  }
}
void xp_update_bytes(UpdateCanvas* c, const char* format, unsigned done, unsigned total) {
  snprintf(c->bytes, sizeof(c->bytes), format, done, total);
}
void xp_update_result(UpdateCanvas* c, const char* removed, const char* failed) {
  c->resultText = std::to_string(c->clearedCount) + " " + removed;
  if (c->failedCount > 0) c->resultText += ", " + std::to_string(c->failedCount) + " " + failed;
}
void xp_update_status_text(UpdateCanvas* c, const char* downloading, const char* family, unsigned index,
                           unsigned count) {
  c->statusText =
      std::string(downloading) + " " + family + " (" + std::to_string(index) + "/" + std::to_string(count) + ")";
}
const char* xp_update_string(const UpdateCanvas* c, uint8_t slot) {
  if (slot < 45) return c->labels[slot];
  switch (slot) {
    case 45:
      return c->errorMessage_.c_str();
    case 46:
      return c->currentVersion.c_str();
    case 47:
      return c->newVersion.c_str();
    case 48:
      return c->bytes;
    case 49:
      return c->statusText.c_str();
    case 50:
      return c->resultText.c_str();
    case 51:
      return c->percentText;
    default:
      return "";
  }
}
bool xp_update_is_ota(const UpdateCanvas* c) { return c->painting.kind == XP_UI_UPDATE_OTA; }
void xp_update_map(const UpdateCanvas* c, const char** labels) {
  const auto hints = c->mappedInput.mapLabels(labels[0], labels[1], labels[2], labels[3]);
  labels[0] = hints.btn1;
  labels[1] = hints.btn2;
  labels[2] = hints.btn3;
  labels[3] = hints.btn4;
}
XpUiRect xp_update_screen(const UpdateCanvas* c, int* spacing, uint8_t* kind) {
  static_assert(BaseTheme::PROGRESS_LABEL_GAP == 15);
  *spacing = UITheme::getInstance().getMetrics().verticalSpacing;
  *kind = c->painting.kind;
  return {0, 0, int16_t(c->renderer.getScreenWidth()), int16_t(c->renderer.getScreenHeight())};
}
UpdateCanvas* xp_update_canvas(const char* name, const char* const* labels) {
  auto c = makeUniqueNoThrow<UpdateCanvas>(name, renderer, mappedInputManager);
  if (c) std::copy_n(labels, std::size(c->labels), c->labels);
  return c.release();
}
void xp_update_release(UpdateCanvas* c) { delete c; }
void xp_update_lock(UpdateCanvas* c) { xSemaphoreTakeRecursive(c->resourceMutex, portMAX_DELAY); }
void xp_update_unlock(UpdateCanvas* c) { xSemaphoreGiveRecursive(c->resourceMutex); }
void xp_update_detach(UpdateCanvas* c) {
  c->forget();
  c->commands.reset();
  c->capacity = 0;
}
bool xp_update_bands() {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  return display.usesBandPath();
#else
  return false;
#endif
}
XpUiUpdateFeedback* xp_update_layout(UpdateCanvas* c, uint32_t percent, XpUiUpdateLayout* out, uint16_t* rows) {
  c->layout(*out, percent);
  *rows = c->paintedRowCount();
  return &c->next;
}
void xp_update_unlend(UpdateCanvas* c) { c->releaseText(); }
uint8_t xp_update_row(const UpdateCanvas* c, uint16_t i, XpUiSettingsRow* out) { return c->row(i, *out); }
bool xp_update_reserve(UpdateCanvas* c, uint16_t n, XpUiBuffer* out) {
  if (!c->reserve(n)) return false;
  *out = {c->commands.get(), nullptr, c->capacity, 0};
  return true;
}
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
// The record of the shown picture and the commands behind it. A replay gets them only while
// that record is the source of the screen, with the temporary text of the fonts.
void* xp_update_loan(UpdateCanvas* c, XpUiBuffer* bank, bool replay) {
  void* record = c->completed.record;
  if (replay) {
    if (c->renderer.presentationSource() != record) return nullptr;
  }
  *bank = {c->commands.get(), nullptr, c->capacity, 0};
  return record;
}

void xp_update_log_bar(int percent) { BaseTheme::logProgressBar(percent, 100); }
#endif
#if !FREEINK_BAND_ONLY
const char* xp_update_buffer_text(UpdateCanvas*, uint32_t);
void xp_update_buffer_chrome(UpdateCanvas*, uint8_t, const char**);
bool xp_update_a4() {
#if FREEINK_DEVICE_EEGO_A4
  return true;
#else
  return false;
#endif
}
int xp_update_line(UpdateCanvas* c) { return c->renderer.getLineHeight(UI_10_FONT_ID); }
XpUiRect xp_update_region(const UpdateCanvas* c) { return c->region; }
static bool drawProgressWindow(XpUiScene scene, const XpUiPaint& paint, XpUiRect region) {
  if (!region.h) return renderer.drawUiScene(scene, &paint);
  const auto saved = renderer.getClipRect();
  renderer.setClipRect(region.x, region.y, region.w, region.h);
  renderer.fillRect(region.x, region.y, region.w, region.h, false);
  const bool ok = renderer.drawUiScene(scene, &paint);
  renderer.setClipRect(saved[0], saved[1], saved[2], saved[3]);
  return ok;
}

bool xp_update_buffered(UpdateCanvas* c, const XpUiScene* scene, XpUiRect region) {
  c->region = region;
#if FREEINK_UC8253_RESIDENT_ONLY
  if (display.usesBandPath()) return false;
#endif
  return drawProgressWindow(*scene, c->rustResources(), region);
}
#endif
}
#if !FREEINK_BAND_ONLY
XpUiPaint UpdateCanvas::rustResources() {
  return {this, nullptr, nullptr,
          [](void* p, uint32_t h, uint32_t g) -> uint8_t {
            return g == 1 && (h == 0x80000001 || h == 0x80000002 || h == 0x80000003 ||
                              xp_update_buffer_text(static_cast<UpdateCanvas*>(p), h) != nullptr);
          },
          [](void* p, const XpGlyphTarget*, const XpUiCommand* c, XpUiRect clip) {
            auto& self = *static_cast<UpdateCanvas*>(p);
            const auto r = c->rect;
            if (c->resource == 0x80000001) {
              const char* labels[6];
              xp_update_buffer_chrome(&self, 0, labels);
              GUI.drawHeader(self.renderer, Rect{r.x, r.y, r.w, r.h}, labels[0], labels[1]);
            } else if (c->resource == 0x80000002) {
              const char* labels[6];
              xp_update_buffer_chrome(&self, c->font, labels);
              GUI.drawButtonHints(self.renderer, labels[2], labels[3], labels[4], labels[5]);
            } else if (c->resource == 0x80000003)
              LOG_DBG("UI", "Drawing progress bar: current=%u, total=%u, percent=%d", unsigned(c->font), 100,
                      unsigned(c->font));
            else
              self.renderer.drawUiText(*c, clip, xp_update_buffer_text(&self, c->resource));
          }};
}
#endif
