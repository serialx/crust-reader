#include "UpdateCanvas.h"

#include <HalStorage.h>
#include <I18n.h>
#include <Memory.h>
#include <esp_rom_crc.h>

#include <numeric>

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
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
bool UpdateCanvas::freeze(void* p, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip) {
  auto& self = *static_cast<UpdateCanvas*>(p);
  if (c.resource == 0x80000001u) return frame.screenHeader(c, clip, self.screenTitle(), self.headerSubtitle(), true);
  if (c.resource == 0x80000002u) return frame.stamp(self.rustResources().resource, p, c, clip);
  if (c.resource == 0x80000003u) return true;
  return frame.text(c, clip, self.text(c.resource));
}

bool UpdateCanvas::describe(void* p, const XpUiCommand& c, SleepListLeaf& leaf) {
  auto& self = *static_cast<UpdateCanvas*>(p);
  switch (c.resource) {
    case 0x80000001u:
      leaf.kind = SleepListLeaf::Kind::Header;
      leaf.labels[0] = self.screenTitle();
      leaf.labels[1] = self.headerSubtitle();
      leaf.back = true;
      return true;
    case 0x80000002u: {
      leaf.kind = SleepListLeaf::Kind::Footer;
      const auto hints = self.completed.footer;
      leaf.labels[0] = hints.btn1;
      leaf.labels[1] = hints.btn2;
      leaf.labels[2] = hints.btn3;
      leaf.labels[3] = hints.btn4;
      return true;
    }
    case 0x80000003u:
      // The progress geometry is in the scene. This resource only logged the update.
      leaf.kind = SleepListLeaf::Kind::Custom;
      leaf.custom = [](GfxRenderer&, ListBandPresentation&, const XpUiCommand&, XpUiRect, const SleepListLeaf&) {
        return true;
      };
      return true;
    default:
      leaf.labels[0] = self.text(c.resource);
      return leaf.labels[0] != nullptr;
  }
}

// Only borrow completed commands while this exact receipt is still the root.
extern "C" uint16_t xp_update_loan(UpdateCanvas* canvas, const XpUiCommand** commands, bool* fonts) {
  const auto* source = canvas->renderer.presentationSource();
  if (!source || source != &canvas->completed.receipt.source || source->owner != canvas) return 0;
  const auto count = canvas->completed.receipt.commands;
  if (!count || count > canvas->capacity || !canvas->commands) return 0;
  *commands = canvas->commands.get();
  *fonts = canvas->painting.kind == XP_UI_UPDATE_FONTS;
  if (*fonts) canvas->prepareText();
  return count;
}

bool deliverUpdateBands(void* raw, const XpUiScene& scene, PresentationSource::Use visit, void* context,
                        DetachedRows* rows, bool repeat) {
  auto& canvas = *static_cast<UpdateCanvas*>(raw);
  const auto& receipt = canvas.completed.receipt;
  if (repeat)
    return captureSleepList(canvas.renderer, scene.commands, scene.command_count, receipt, raw, UpdateCanvas::describe,
                            *rows);
  auto frame = makeUniqueNoThrow<ListBandPresentation>(canvas.renderer, scene);
  if (!frame) return false;
  frame->replay(receipt);
  const auto freeze = [](void* owner, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip) {
    auto& self = *static_cast<UpdateCanvas*>(owner);
    SleepListLeaf leaf;
    return UpdateCanvas::describe(owner, c, leaf) && freezeListLeaf(self.renderer, frame, c, clip, leaf);
  };
  return frame->prepare(canvas.rustResources(), freeze, true) && frame->reproducesOriginal() &&
         ListBandPresentation::deliver(std::move(frame), visit, context, rows);
}

bool UpdateCanvas::prepareBands(ListBandPresentation& frame, const XpUiScene& scene,
                                PresentationSource::Replay replay) {
  receipt = ListBandPresentation::Receipt{};
  footer = {};
  receipt.source = {this, replay};
  receipt.commands = scene.command_count;
  frame.record(receipt);
  if (!frame.prepare(rustResources(), freeze, true) || !frame.install()) return false;
  for (unsigned i = 0; i < scene.command_count; ++i) {
    const auto& c = scene.commands[i];
    if (c.resource == 0x80000003u) BaseTheme::logProgressBar(c.font, 100);
  }
#if FREEINK_BAND_ONLY
  if (display.supportsProgressWindow() && painting.kind != XP_UI_UPDATE_CACHE) {
    region = progressRegion(scene);
    if (!region.h || !frame.progressWindow(region, previous)) region = {};
  }
#endif
  for (unsigned i = 0; i < scene.command_count; ++i) {
    if (scene.commands[i].resource == 0x80000002u) footer = hintLabels(scene.commands[i].font);
  }

  return true;
}
void UpdateCanvas::commit() {
  const auto list = next.list;
  ::new (&completed) decltype(completed){list, receipt, footer};
  renderer.publishPresentation(&completed.receipt.source);
}
#endif
XpUiRect UpdateCanvas::progressRegion(const XpUiScene& scene) {
  const bool font = painting.kind == XP_UI_UPDATE_FONTS;
  for (unsigned i = 0; i < scene.command_count; ++i) {
    const auto& c = scene.commands[i];
    if (c.resource != 0x80000003u) continue;
    const auto& m = UITheme::getInstance().getMetrics();
    int h = renderer.getScreenHeight() - c.rect.y;
    if (painting.kind != XP_UI_UPDATE_OTA)
      h = c.rect.h + renderer.getLineHeight(UI_10_FONT_ID) +
          (font ? BaseTheme::PROGRESS_LABEL_GAP : 2 * m.verticalSpacing);
    return {0, c.rect.y, int16_t(renderer.getScreenWidth()), int16_t(h)};
  }

  return {};
}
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
const char* UpdateCanvas::text(uint32_t handle) const {
  if (handle > 0 && handle < 0x40000000u) {
    XpUiSettingsRow value{};
    if (!row((handle - 1) / 4, value)) return nullptr;
    switch ((handle - 1) % 4) {
      case 0:
        return value.label;
      case 1:
        return value.subtitle;
      case 2:
        return value.value;
      default:
        return nullptr;
    }
  }
  switch (handle) {
    case 0x40000001:
      return labels[4 /* STR_CHECKING_UPDATE */];
    case 0x40000002:
      return labels[43 /* STR_UPDATING */];
    case 0x40000003:
      return labels[29 /* STR_NO_UPDATE */];
    case 0x40000004:
      return labels[42 /* STR_UPDATE_FAILED */];
    case 0x40000005:
      return labels[41 /* STR_UPDATE_COMPLETE */];
    case 0x40000006:
      return labels[31 /* STR_POWER_ON_HINT */];
    case 0x40000007:
      return labels[44 /* STR_VALIDATING_FIRMWARE */];
    case 0x40000008:
      return labels[19 /* STR_FIRMWARE_UPDATE_DO_NOT_POWER_OFF */];
    case 0x40000009:
      return labels[34 /* STR_RESTARTING_HINT */];
    case 0x4000000a:
      return labels[33 /* STR_RECOVERY_MODE_HINT */];
    case 0x4000000b:
      return labels[25 /* STR_LOADING_FONT_LIST */];
    case 0x4000000c:
      return labels[28 /* STR_NO_FONTS_AVAILABLE */];
    case 0x4000000d:
      return labels[21 /* STR_FONT_INSTALLED */];
    case 0x4000000e:
      return labels[22 /* STR_FONT_INSTALL_FAILED */];
    case 0x4000000f:
      return labels[6 /* STR_CLEARING_CACHE */];
    case 0x40000010:
      return labels[2 /* STR_CACHE_CLEARED */];
    case 0x40000011:
      return labels[8 /* STR_CLEAR_CACHE_FAILED */];
    case 0x40000012:
      return labels[5 /* STR_CHECK_SERIAL_OUTPUT */];
    case 0x40000019:
      return percentText;
    case 0x4000001a:
      return painting.kind == XP_UI_UPDATE_OTA ? labels[26 /* STR_NEW_UPDATE */]
                                               : labels[10 /* STR_CLEAR_READING_CACHE */];
    case 0x4000001b:
      return labels[9 /* STR_CLEAR_CACHE_WARNING_2 */];
    case 0x4000001c:
      return labels[3 /* STR_CANCEL */];
    case 0x4000001d:
      return painting.kind == XP_UI_UPDATE_OTA ? labels[38 /* STR_UPDATE */] : labels[7 /* STR_CLEAR_BUTTON */];
    default:
      return dynamicText(handle);
  }
}

void UpdateCanvas::layout(XpUiUpdateLayout& layout, uint32_t percentage) {
#if FREEINK_BAND_ONLY
  previous = renderer.displayedSource() == &completed.receipt.source
                 ? ListBandPresentation::previousProgress(renderer, completed.receipt)
                 : 0;
#endif
  forget();
  region = {};
  ::new (&next) XpUiUpdateFeedback{};
  if (painting.kind == XP_UI_UPDATE_FONTS) prepareRows();
  prepareText();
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
[[gnu::noinline]] void UpdateCanvas::hints(uint8_t kind) const {
  const auto hints = hintLabels(kind);
  GUI.drawButtonHints(renderer, hints.btn1, hints.btn2, hints.btn3, hints.btn4);
}

MappedInputManager::Labels UpdateCanvas::hintLabels(uint8_t kind) const {
  const char* back = labels[1 /* STR_BACK */];
  const char* confirm = "";
  const char* up = "";
  const char* down = "";
  switch (kind) {
    case 0:
      break;
    case 1:
      back = labels[3 /* STR_CANCEL */];
      break;
    case 2:
      confirm = labels[37 /* STR_SELECT */];
      up = labels[14 /* STR_DIR_UP */];
      down = labels[13 /* STR_DIR_DOWN */];
      break;
    case 3:
      confirm = labels[30 /* STR_OPEN */];
      up = labels[14 /* STR_DIR_UP */];
      down = labels[13 /* STR_DIR_DOWN */];
      break;
    case 4:
      confirm = fontConfirmLabel();
      if (paintedRowCount()) {
        up = labels[14 /* STR_DIR_UP */];
        down = labels[13 /* STR_DIR_DOWN */];
      }
      break;
    case 5:
      confirm = labels[35 /* STR_RETRY */];
      break;
  }
  return mappedInput.mapLabels(back, confirm, up, down);
}
const char* UpdateCanvas::screenTitle() const {
  switch (painting.kind) {
    case XP_UI_UPDATE_OTA:
      return labels[38 /* STR_UPDATE */];
    case XP_UI_UPDATE_SD:
      return painting.recovery ? labels[32 /* STR_RECOVERY_MODE */] : labels[36 /* STR_SD_FIRMWARE_UPDATE */];
    case XP_UI_UPDATE_FONTS:
      return labels[20 /* STR_FONT_BROWSER */];
    case XP_UI_UPDATE_CACHE:
      return labels[10 /* STR_CLEAR_READING_CACHE */];
  }
  return "";
}

XpUiPaint UpdateCanvas::rustResources() {
  return {this, nullptr, nullptr,
          [](void* p, uint32_t h, uint32_t g) -> uint8_t {
            return g == 1 && (h == 0x80000001 || h == 0x80000002 || h == 0x80000003 ||
                              static_cast<UpdateCanvas*>(p)->text(h) != nullptr);
          },
          [](void* p, const XpGlyphTarget*, const XpUiCommand* c, XpUiRect clip) {
            const auto& self = *static_cast<UpdateCanvas*>(p);
            const auto r = c->rect;
            if (c->resource == 0x80000001) {
              GUI.drawHeader(self.renderer, Rect{r.x, r.y, r.w, r.h}, self.screenTitle(), self.headerSubtitle());
            } else if (c->resource == 0x80000002) {
              self.hints(c->font);
            } else if (c->resource == 0x80000003)
              LOG_DBG("UI", "Drawing progress bar: current=%u, total=%u, percent=%d", unsigned(c->font), 100,
                      unsigned(c->font));
            else
              self.renderer.drawUiText(*c, clip, self.text(c->resource));
          }};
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

bool UpdateCanvas::showDownloadAllRow() const {
  return std::any_of(filteredIndices_.begin(), filteredIndices_.end(),
                     [&](int familyIndex) { return !families_[familyIndex].installed; });
}

bool UpdateCanvas::showUpdateAllRow() const {
  return std::any_of(filteredIndices_.begin(), filteredIndices_.end(),
                     [&](int familyIndex) { return families_[familyIndex].hasUpdate; });
}

int UpdateCanvas::specialRowCount() const { return (showDownloadAllRow() ? 1 : 0) + (showUpdateAllRow() ? 1 : 0); }

bool UpdateCanvas::isDownloadAllRow(int index) const { return showDownloadAllRow() && index == 0; }

bool UpdateCanvas::isUpdateAllRow(int index) const {
  return showUpdateAllRow() && index == (showDownloadAllRow() ? 1 : 0);
}

int UpdateCanvas::listItemCount() const {
  return filteredIndices_.empty() ? 0 : static_cast<int>(filteredIndices_.size()) + specialRowCount();
}

int UpdateCanvas::familyIndexFromList(const int listIndex) const {
  const int filteredIndex = listIndex - specialRowCount();
  if (filteredIndex < 0 || filteredIndex >= static_cast<int>(filteredIndices_.size())) return -1;
  return filteredIndices_[filteredIndex];
}

int UpdateCanvas::groupMemberCount(const int scriptGroupIndex) const {
  if (scriptGroupIndex < 0 || scriptGroupIndex >= static_cast<int>(scriptGroupLabels_.size())) return 0;
  const uint32_t groupBit = uint32_t{1} << scriptGroupIndex;
  return static_cast<int>(std::count_if(families_.begin(), families_.end(),
                                        [&](const auto& family) { return (family.scriptMask & groupBit) != 0; }));
}

void UpdateCanvas::buildFilteredIndices(const int groupListIndex) {
  ResourceLock resources(*this);
  filteredIndices_.clear();
  filteredIndices_.reserve(families_.size());
  filteredIndices_.resize(families_.size());
  std::iota(filteredIndices_.begin(), filteredIndices_.end(), 0);
  if (groupListIndex <= 0) return;

  const uint32_t groupBit = uint32_t{1} << (groupListIndex - 1);
  std::erase_if(filteredIndices_, [&](int familyIndex) { return !(families_[familyIndex].scriptMask & groupBit); });
}

size_t UpdateCanvas::totalDownloadSize() const {
  return std::accumulate(filteredIndices_.begin(), filteredIndices_.end(), size_t{0}, [&](size_t sum, int familyIndex) {
    return sum + (!families_[familyIndex].installed ? families_[familyIndex].totalSize : 0);
  });
}

size_t UpdateCanvas::totalUpdateSize() const {
  return std::accumulate(filteredIndices_.begin(), filteredIndices_.end(), size_t{0}, [&](size_t sum, int familyIndex) {
    return sum + (families_[familyIndex].hasUpdate ? families_[familyIndex].totalSize : 0);
  });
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

void UpdateCanvas::rebuildRowItems() {
  switch (painting.phase) {
    case GROUP_LIST:
      rebuildGroupRowItems();
      return;
    case FAMILY_LIST:
      rebuildFamilyRowItems();
      return;
    case WIFI_SELECTION:
    case LOADING_MANIFEST:
    case DOWNLOADING:
    case COMPLETE:
    case ERROR:
      rowLabels_.clear();
      rowItems_.clear();
      return;
  }
}

void UpdateCanvas::rebuildGroupRowItems() {
  const int listSize = groupListItemCount();
  rowLabels_.assign(listSize, std::string());
  rowItems_.clear();
  rowItems_.reserve(listSize);
  for (int rowIndex = 0; rowIndex < listSize; rowIndex++) {
    fui::ListItem item;
    item.label = rowIndex == 0 ? labels[0 /* STR_ALL_FONTS */] : str(scriptGroupLabels_[rowIndex - 1]);
    const int memberCount = rowIndex == 0 ? static_cast<int>(families_.size()) : groupMemberCount(rowIndex - 1);
    rowLabels_[rowIndex] = std::to_string(memberCount);
    item.value = rowLabels_[rowIndex].c_str();
    item.actionValue = static_cast<int16_t>(rowIndex);
    rowItems_.push_back(item);
  }
}

void UpdateCanvas::rebuildFamilyRowItems() {
  const int listSize = listItemCount();
  rowLabels_.assign(listSize, std::string());
  rowItems_.clear();
  rowItems_.reserve(listSize);
  for (int i = 0; i < listSize; i++) {
    fui::ListItem item;
    if (isDownloadAllRow(i)) {
      rowLabels_[i] = std::string(labels[17 /* STR_DOWNLOAD_ALL */]) + " (" + formatSize(totalDownloadSize()) + ")";
      item.label = rowLabels_[i].c_str();
    } else if (isUpdateAllRow(i)) {
      rowLabels_[i] = std::string(labels[39 /* STR_UPDATE_ALL */]) + " (" + formatSize(totalUpdateSize()) + ")";
      item.label = rowLabels_[i].c_str();
    } else {
      const auto& family = families_[familyIndexFromList(i)];
      item.label = str(family.name);
      if (family.description != 0) item.subtitle = str(family.description);
      if (family.hasUpdate) {
        item.value = labels[40 /* STR_UPDATE_AVAILABLE */];
      } else if (family.installed) {
        item.value = labels[23 /* STR_INSTALLED */];
      }
    }
    item.actionValue = static_cast<int16_t>(i);
    rowItems_.push_back(item);
  }
}

std::string UpdateCanvas::formatSize(size_t bytes) {
  char buf[32];
  if (bytes >= 1024 * 1024) {
    snprintf(buf, sizeof(buf), "%.1f MB", static_cast<double>(bytes) / (1024.0 * 1024.0));
  } else if (bytes >= 1024) {
    snprintf(buf, sizeof(buf), "%.0f KB", static_cast<double>(bytes) / 1024.0);
  } else {
    snprintf(buf, sizeof(buf), "%zu B", bytes);
  }
  return buf;
}

void UpdateCanvas::prepareRows() {
  if (painting.phase != GROUP_LIST && painting.phase != FAMILY_LIST) {
    cachedPhase = painting.phase;
    return;
  }
  if (rowsDirty_.exchange(false) || cachedPhase != painting.phase) {
    rebuildRowItems();
    cachedPhase = painting.phase;
  }
}
bool UpdateCanvas::row(uint16_t index, XpUiSettingsRow& out) const {
  if (index >= rowItems_.size()) return false;
  const auto& value = rowItems_[index];
  out = {value.label, value.subtitle, value.value, 0, 0, 0, 1, 0};
  return true;
}
const char* UpdateCanvas::headerSubtitle() const {
  if (painting.phase != FAMILY_LIST || !hasGroupScreen()) return nullptr;
  const int group = painting.groups.selected - 1;
  return group >= 0 && group < static_cast<int>(scriptGroupLabels_.size()) ? str(scriptGroupLabels_[group])
                                                                           : labels[0 /* STR_ALL_FONTS */];
}
const char* UpdateCanvas::fontConfirmLabel() const {
  const int index = paintedSelectedIndex();
  if (filteredIndices_.empty()) return "";
  if (isUpdateAllRow(index)) return labels[38 /* STR_UPDATE */];
  if (!isDownloadAllRow(index)) {
    const int family = familyIndexFromList(index);
    if (family >= 0 && families_[family].installed && !families_[family].hasUpdate) return labels[12 /* STR_DELETE */];
  }
  return labels[15 /* STR_DOWNLOAD */];
}
void UpdateCanvas::prepareText() {
  if (painting.kind == XP_UI_UPDATE_OTA) {
    if (painting.phase == 2 && currentVersion.empty()) {
      currentVersion = std::string(labels[11 /* STR_CURRENT_VERSION */]) + CROSSPOINT_VERSION;
      newVersion =
          std::string(labels[27 /* STR_NEW_VERSION */]) + (latest ? latest : updater.getLatestVersion().c_str());
    }
    snprintf(bytes, sizeof(bytes), "%u / %u", unsigned(painting.processed), unsigned(painting.total));
    return;
  }
  if (painting.kind == XP_UI_UPDATE_CACHE && painting.phase == 2) {
    resultText = std::to_string(clearedCount) + " " + labels[24 /* STR_ITEMS_REMOVED */];
    if (failedCount > 0) resultText += ", " + std::to_string(failedCount) + " " + labels[18 /* STR_FAILED_LOWER */];
  }
  if (painting.kind != XP_UI_UPDATE_FONTS) return;
  if (painting.phase != DOWNLOADING) return;
  if (painting.family_index < 0 || painting.family_index >= static_cast<int>(families_.size())) return;
  statusText = std::string(labels[16 /* STR_DOWNLOADING */]) + " " + str(families_[painting.family_index].name) + " (" +
               std::to_string(painting.file_index + 1) + "/" + std::to_string(painting.file_count) + ")";
}
const char* UpdateCanvas::dynamicText(uint32_t handle) const {
  switch (handle) {
    case 0x40000014:
      return currentVersion.c_str();
    case 0x40000015:
      return newVersion.c_str();
    case 0x40000016:
      return bytes;
    case 0x40000018:
      return resultText.c_str();
    case 0x40000013:
      return errorMessage_.c_str();
    case 0x40000017:
      return statusText.c_str();
    default:
      return "";
  }
}

void UpdateCanvas::setFamilyStatus(ManifestFamily& family, bool installed, bool update) {
  ResourceLock resources(*this);
  family.installed = installed;
  family.hasUpdate = update;
  rowsDirty_ = true;
}
void UpdateCanvas::releaseText() { std::string().swap(statusText); }

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
bool prepareUpdateBands(void* raw, ListBandPresentation& frame, const XpUiScene& scene,
                        PresentationSource::Replay replay) {
  return static_cast<UpdateCanvas*>(raw)->prepareBands(frame, scene, replay);
}
void commitUpdateBands(void* raw, unsigned bands) {
  auto& canvas = *static_cast<UpdateCanvas*>(raw);
  canvas.commit();
  LOG_INF("FBF", "%s bands=%u", canvas.name, bands);
}
#endif
extern "C" {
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
XpUiUpdateFeedback* xp_update_layout(UpdateCanvas* c, const XpUiUpdateState* state, uint32_t percent,
                                     XpUiUpdateLayout* out, uint16_t* rows) {
  c->painting = *state;
  c->layout(*out, percent);
  *rows = c->paintedRowCount();
  return &c->next;
}
void xp_update_unlend(UpdateCanvas* c) { c->releaseText(); }
const char* xp_update_label(const UpdateCanvas* c, uint32_t h) { return c->text(h); }
uint8_t xp_update_row(const UpdateCanvas* c, uint16_t i, XpUiSettingsRow* out) { return c->row(i, *out); }
bool xp_update_reserve(UpdateCanvas* c, uint16_t n, XpUiBuffer* out) {
  if (!c->reserve(n)) return false;
  *out = {c->commands.get(), nullptr, c->capacity, 0};
  return true;
}
XpUiRect xp_update_region(const UpdateCanvas* c) { return c->region; }
#if !FREEINK_BAND_ONLY
static bool drawProgressWindow(XpUiScene scene, const XpUiPaint& paint, XpUiRect region) {
  if (!region.h) return renderer.drawUiScene(scene, &paint);
  // Clear bypasses clipping, so replace the full-plane clear with a bounded fill.
  if (scene.command_count && scene.commands[0].kind == XP_UI_CLEAR) {
    ++scene.commands;
    --scene.command_count;
  }
  const auto saved = renderer.getClipRect();
  renderer.setClipRect(region.x, region.y, region.w, region.h);
  renderer.fillRect(region.x, region.y, region.w, region.h, false);
  const bool ok = renderer.drawUiScene(scene, &paint);
  renderer.setClipRect(saved[0], saved[1], saved[2], saved[3]);
  return ok;
}

uint8_t xp_update_buffered(UpdateCanvas* c, XpUiScene* view) {
  auto& scene = *view;
  const auto& painting = c->painting;
  auto& region = c->region;
  const auto paint = c->rustResources();
  if (scene.refresh == XP_UI_NONE) {
    return 2;
  }
  const bool font = painting.kind == XP_UI_UPDATE_FONTS;
  const bool repeat = font ? painting.processed > 0 : painting.last_percent <= 100;
  if (repeat) region = c->progressRegion(scene);
#if FREEINK_DEVICE_EEGO_A4
  if (!font && painting.kind != XP_UI_UPDATE_CACHE && painting.last_percent <= 100) {
    if (region.h && c->next.last_percent / 10 == painting.last_percent / 10) {
      return 2;
    }
    if (!region.h && painting.last_percent >= 10) {
      scene.refresh = XP_UI_FULL;
      c->next.last_percent = 101;
    }
  }
#endif
#if FREEINK_UC8253_RESIDENT_ONLY
  if (display.usesBandPath() || !drawProgressWindow(scene, paint, region))
#else
  if (!drawProgressWindow(scene, paint, region))
#endif

    return 0;
  return 1;
}
#endif
}
