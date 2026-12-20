#include "CalibreConnectActivity.h"

#include <ESPmDNS.h>
#include <GfxRenderer.h>
#include <I18n.h>
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <Memory.h>
#include <PreparedTextLines.h>
#endif
#include <WiFi.h>

#include "CrossPointSettings.h"
#include "MappedInputManager.h"
#include "NetworkUiBinding.h"
#include "SdCardFontSystem.h"
#include "SilentRestart.h"
#include "WifiSelectionActivity.h"
#include "components/UITheme.h"
#include "fontIds.h"
#include "util/TaskWatchdog.h"
namespace {
constexpr const char* HOSTNAME = "crosspoint";
}
static_assert(sizeof(XpUiCalibreState) == 28 && alignof(XpUiCalibreState) == 4);
static_assert(sizeof(XpUiCalibreUpload) == 16 && alignof(XpUiCalibreUpload) == 4);
static_assert(sizeof(XpUiCalibreLayout) == 40 && alignof(XpUiCalibreLayout) == 4);
static_assert(sizeof(XpUiCalibreServices) == 4 * sizeof(void*));
void CalibreConnectActivity::onEnter() {
  Activity::onEnter();
  run(XP_UI_NETWORK_ENTER);
}
void CalibreConnectActivity::onExit() {
  Activity::onExit();
  const bool restoreFonts = webServer != nullptr;
  webServer.reset();
  run(XP_UI_NETWORK_EXIT);
  if (restoreFonts) {
    sdFontSystem.refreshIfDirty();
    sdFontSystem.applyUiFont(renderer, SETTINGS.uiFontFamilyName);
  }
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  forgetListPresentation();
  extendedTransferLabels.reset();
#endif
}
void CalibreConnectActivity::onWifiSelectionComplete(bool connected) { run(XP_UI_NETWORK_CHILD_RESULT, connected); }
void CalibreConnectActivity::loop() {
  consumeRejectedInput();
  // Transport progress and the existing cancel policy continue during rejection.
  run(XP_UI_NETWORK_TICK);
}
void CalibreConnectActivity::run(XpUiNetworkEvent event, bool value) {
  XpUiCalibreState next;
  {
    ModelLock lock(*this);
    next = model;
  }
  XpUiInput input{};
  if (mappedInput.wasPressed(MappedInputManager::Button::Back)) input.pressed = XP_UI_BACK;
  CallContext context{*this, {}};
  const XpUiCalibreServices services{&context, service, publish, upload};
  xp_ui_network_calibre_run(&next, &services, event, &input, value);
}
uint32_t CalibreConnectActivity::service(void* context, uint32_t operation, uint32_t value) {
  auto& call = *static_cast<CallContext*>(context);
  auto& self = call.activity;
  switch (static_cast<XpUiCalibreCall>(operation)) {
    case XP_UI_CALIBRE_NOW:
      return millis();
    case XP_UI_CALIBRE_PAINT:
      self.requestUpdate();
      break;
    case XP_UI_CALIBRE_WIFI_CONNECTED:
      return WiFi.status() == WL_CONNECTED;
    case XP_UI_CALIBRE_WIFI_PRESENT:
      return WiFi.getMode() != WIFI_MODE_NULL;
    case XP_UI_CALIBRE_WIFI_DISCONNECT:
      WiFi.disconnect(false);
      break;
    case XP_UI_CALIBRE_DELAY:
      delay(value);
      break;
    case XP_UI_CALIBRE_RESTART:
      silentRestart();
      break;
    case XP_UI_CALIBRE_MDNS_END:
      MDNS.end();
      break;
    case XP_UI_CALIBRE_MDNS_BEGIN:
      if (MDNS.begin(HOSTNAME)) LOG_DBG("CAL", "mDNS started: http://%s.local/", HOSTNAME);
      break;
    case XP_UI_CALIBRE_CACHE_RELEASE: {
      RenderLock lock;
      sdFontSystem.releaseForStorage(self.renderer);
    } break;
    case XP_UI_CALIBRE_SERVER_BEGIN:
      self.webServer.reset(new CrossPointWebServer());
      self.webServer->begin();
      break;
    case XP_UI_CALIBRE_SERVER_RUNNING:
      return self.webServer && self.webServer->isRunning();
    case XP_UI_CALIBRE_HANDLE_CLIENT:
      self.webServer->handleClient();
      break;
    case XP_UI_CALIBRE_WATCHDOG:
      resetTaskWatchdogIfSubscribed();
      break;
    case XP_UI_CALIBRE_YIELD:
      yield();
      break;
    case XP_UI_CALIBRE_BACK:
      return self.mappedInput.wasPressed(MappedInputManager::Button::Back);
    case XP_UI_CALIBRE_DROP_UPLOAD:
      call.upload.reset();
      break;
    case XP_UI_CALIBRE_FINISH:
      self.finish();
      break;
    case XP_UI_CALIBRE_CONNECTED_DETAILS: {
      ResourceLock lock(self);
      self.connectedIP = WiFi.localIP().toString().c_str();
      self.connectedSSID = WiFi.SSID().c_str();
      break;
    }
    case XP_UI_CALIBRE_SELECT_WIFI:
      self.startActivityForResult(std::make_unique<WifiSelectionActivity>(self.renderer, self.mappedInput,
                                                                          WifiSelectionActivity::PopupAfter::Cancel),
                                  [&self](const ActivityResult& result) {
                                    if (!result.isCancelled) {
                                      const auto& wifi = std::get<WifiResult>(result.data);
                                      ResourceLock lock(self);
                                      self.connectedIP = wifi.ip;
                                      self.connectedSSID = wifi.ssid;
                                    }
                                    self.onWifiSelectionComplete(!result.isCancelled);
                                  });
      break;
    case XP_UI_CALIBRE_LOG_GAP:
      LOG_DBG("CAL", "WARNING: %lu ms gap since last handleClient", static_cast<unsigned long>(value));
      break;
  }
  return 0;
}
void CalibreConnectActivity::publish(void* context, const XpUiCalibreState* state, uint32_t changes) {
  auto& call = *static_cast<CallContext*>(context);
  auto& self = call.activity;
  if (changes) {
    ResourceLock resourceLock(self);
    if (changes & XP_UI_CALIBRE_CLEAR_ALL) {
      self.connectedIP.clear();
      self.connectedSSID.clear();
      self.currentUploadName.clear();
      self.lastCompleteName.clear();
    }
    if (changes & XP_UI_CALIBRE_COPY_UPLOAD) self.currentUploadName = call.upload->filename;
    if (changes & XP_UI_CALIBRE_CLEAR_UPLOAD) self.currentUploadName.clear();
    if (changes & XP_UI_CALIBRE_COPY_COMPLETED) self.lastCompleteName = call.upload->lastCompleteName;
    if (changes & XP_UI_CALIBRE_CLEAR_COMPLETED) self.lastCompleteName.clear();
    ModelLock modelLock(self);
    self.model = *state;
  } else {
    ModelLock lock(self);
    self.model = *state;
  }
}
void CalibreConnectActivity::upload(void* context, XpUiCalibreUpload* out) {
  auto& call = *static_cast<CallContext*>(context);
  auto& self = call.activity;
  call.upload.emplace(self.webServer->getWsUploadStatus());
  const auto& status = *call.upload;
  *out = {static_cast<uint32_t>(status.received),
          static_cast<uint32_t>(status.total),
          static_cast<uint32_t>(status.lastCompleteAt),
          static_cast<uint8_t>(status.inProgress),
          static_cast<uint8_t>(status.filename != self.currentUploadName),
          {0, 0}};
}
const char* CalibreConnectActivity::text(uint32_t handle) {
  switch (handle) {
    case XP_UI_CALIBRE_STARTING_TEXT:
      return tr(STR_CALIBRE_STARTING);
    case XP_UI_CALIBRE_ERROR_TEXT:
      return tr(STR_CONNECTION_FAILED);
    case XP_UI_CALIBRE_SETUP_TEXT:
      return tr(STR_CALIBRE_SETUP);
    case XP_UI_CALIBRE_INSTRUCTION_1:
      return tr(STR_CALIBRE_INSTRUCTION_1);
    case XP_UI_CALIBRE_INSTRUCTION_2:
      return tr(STR_CALIBRE_INSTRUCTION_2);
    case XP_UI_CALIBRE_INSTRUCTION_3:
      return tr(STR_CALIBRE_INSTRUCTION_3);
    case XP_UI_CALIBRE_INSTRUCTION_4:
      return tr(STR_CALIBRE_INSTRUCTION_4);
    case XP_UI_CALIBRE_STATUS_TEXT:
      return tr(STR_CALIBRE_STATUS);
    default:
      return nullptr;
  }
}
bool CalibreConnectActivity::rustSceneCurrent() const { return model.phase == renderingState.phase; }
bool CalibreConnectActivity::buildRustScene(XpUiScene& scene) {
  XpUiCalibreLayout layout;
  uint32_t now;
  return buildCalibreScene(scene, layout, now);
}
bool CalibreConnectActivity::buildCalibreScene(XpUiScene& scene, XpUiCalibreLayout& layout, uint32_t& now) {
  {
    ModelLock lock(*this);
    renderingState = model;
  }
  const auto& m = UITheme::getInstance().getMetrics();
  int width = 0;
  if (renderingState.phase == XP_UI_CALIBRE_STARTING)
    width = renderer.getTextWidth(UI_12_FONT_ID, tr(STR_CALIBRE_STARTING));
  else if (renderingState.phase == XP_UI_CALIBRE_ERROR)
    width = renderer.getTextWidth(UI_12_FONT_ID, tr(STR_CONNECTION_FAILED), EpdFontFamily::BOLD);
  layout = {
      {0, 0, static_cast<int16_t>(renderer.getScreenWidth()), static_cast<int16_t>(renderer.getScreenHeight())},
      UI_10_FONT_ID,
      UI_12_FONT_ID,
      SMALL_FONT_ID,
      static_cast<int16_t>(m.topPadding),
      static_cast<int16_t>(m.headerHeight),
      static_cast<int16_t>(m.tabBarHeight),
      static_cast<int16_t>(m.verticalSpacing),
      static_cast<int16_t>(m.contentSidePadding),
      static_cast<int16_t>(m.progressBarHeight),
      static_cast<int16_t>(renderer.getLineHeight(UI_10_FONT_ID)),
      static_cast<int16_t>(renderingState.phase == XP_UI_CALIBRE_RUNNING ? renderer.getTextHeight(UI_12_FONT_ID) : 0),
      static_cast<int16_t>(width),
      0};
  const XpUiBuffer buffer{commands, nullptr, 14, 0};
  now = renderingState.phase == XP_UI_CALIBRE_RUNNING && renderingState.completed_at > 0 ? millis() : 0;
  return xp_ui_network_calibre_view(&renderingState, &layout, now, &buffer, &scene) == 1;
}
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
struct CalibreConnectActivity::Labels {
  CalibreConnectActivity& activity;
  const Presented& shown;
};

bool CalibreConnectActivity::captureLabels(Presented& shown, const XpUiScene& scene) {
  if (connectedSSID.size() >= sizeof(shown.ssid)) return false;
  memcpy(shown.ssid, connectedSSID.c_str(), connectedSSID.size() + 1);
  const int n = snprintf(shown.address, sizeof(shown.address), "%s%s", tr(STR_IP_ADDRESS_PREFIX), connectedIP.c_str());
  if (n < 0 || size_t(n) >= sizeof(shown.address)) return false;
  size_t used = 0;
  for (unsigned i = 0; i < scene.command_count; ++i) {
    const auto& c = scene.commands[i];
    const bool receiving = c.resource == XP_UI_CALIBRE_RECEIVING_TEXT;
    if (!receiving && c.resource != XP_UI_CALIBRE_COMPLETED_TEXT) continue;
    const char* prefix = receiving ? tr(STR_CALIBRE_RECEIVING) : tr(STR_CALIBRE_RECEIVED);
    const auto& name = receiving ? currentUploadName : lastCompleteName;
    const char* separator = receiving && !name.empty() ? ": " : "";
    const auto length = strlen(prefix) + strlen(separator) + name.size();
    auto joined = makeUniqueNoThrow<char[]>(length + 1);
    if (!joined) return false;
    snprintf(joined.get(), length + 1, "%s%s%s", prefix, separator, name.c_str());
    size_t count = 0;
    const auto width = [](void* p, const char* s) {
      return static_cast<GfxRenderer*>(p)->getTextWidth(SMALL_FONT_ID, s);
    };
    if (!receiving || !name.empty()) {
      const auto bytes = PreparedTextLines::capacity(length, 1);
      auto line = makeUniqueNoThrow<char[]>(bytes);
      if (!line || !PreparedTextLines::emit(joined.get(), c.rect.w - c.rect.x * 2, 1, false, width, &renderer,
                                            line.get(), bytes, count))
        return false;
      joined = std::move(line);
    }
    const auto bytes = strlen(joined.get()) + 1;
    if (used + bytes > sizeof(shown.transfer)) {
      auto both = makeUniqueNoThrow<char[]>(used + bytes);
      if (!both) return false;
      memcpy(both.get(), extendedTransferLabels ? extendedTransferLabels.get() : shown.transfer, used);
      extendedTransferLabels = std::move(both);
    }
    char* labels = extendedTransferLabels ? extendedTransferLabels.get() : shown.transfer;
    if (!receiving) shown.completedOffset = used;
    memcpy(labels + used, joined.get(), bytes);
    used += bytes;
  }
  return true;
}

bool CalibreConnectActivity::describe(void* context, const XpUiCommand& c, SleepListLeaf& leaf) {
  auto& labels = *static_cast<Labels*>(context);
  switch (c.resource) {
    case XP_UI_NETWORK_HEADER:
      leaf.kind = SleepListLeaf::Kind::Header;
      leaf.labels[0] = tr(STR_CALIBRE_WIRELESS);
      leaf.back = true;
      break;
    case XP_UI_NETWORK_FOOTER: {
      leaf.kind = SleepListLeaf::Kind::Footer;
      const auto hints = labels.activity.mappedInput.mapLabels(tr(STR_EXIT), "", "", "");
      leaf.labels[0] = hints.btn1;
      leaf.labels[1] = hints.btn2;
      leaf.labels[2] = hints.btn3;
      leaf.labels[3] = hints.btn4;
      break;
    }
    case XP_UI_CALIBRE_SUBHEADER:
      leaf.kind = SleepListLeaf::Kind::Custom;
      leaf.labels[0] = labels.shown.ssid;
      leaf.labels[1] = labels.shown.address;
      leaf.custom = [](GfxRenderer& renderer, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip,
                       const SleepListLeaf& leaf) {
        struct Subheader {
          GfxRenderer& renderer;
          const SleepListLeaf& leaf;
        } data{renderer, leaf};
        return frame.stamp(
            [](void* p, const XpGlyphTarget*, const XpUiCommand* c, XpUiRect) {
              const auto& data = *static_cast<Subheader*>(p);
              const auto& r = c->rect;
              GUI.drawSubHeader(data.renderer, Rect{r.x, r.y, r.w, r.h}, data.leaf.labels[0], data.leaf.labels[1]);
            },
            &data, c, clip);
      };
      break;
    case XP_UI_CALIBRE_PROGRESS:
      leaf.kind = SleepListLeaf::Kind::Custom;
      leaf.progress = {labels.shown.state.received, labels.shown.state.total};
      leaf.custom = [](GfxRenderer& renderer, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip,
                       const SleepListLeaf& leaf) {
        struct Progress {
          GfxRenderer& renderer;
          const SleepListLeaf& leaf;
        } data{renderer, leaf};
        return frame.stamp(
            [](void* p, const XpGlyphTarget*, const XpUiCommand* c, XpUiRect) {
              const auto& data = *static_cast<Progress*>(p);
              networkui::progress(data.renderer, c->rect, data.leaf.progress.received, data.leaf.progress.total);
            },
            &data, c, clip);
      };
      break;
    case XP_UI_CALIBRE_RECEIVING_TEXT:
    case XP_UI_CALIBRE_COMPLETED_TEXT:
      leaf.labels[0] =
          labels.activity.extendedTransferLabels ? labels.activity.extendedTransferLabels.get() : labels.shown.transfer;
      if (c.resource == XP_UI_CALIBRE_COMPLETED_TEXT) leaf.labels[0] += labels.shown.completedOffset;
      break;
    default:
      leaf.labels[0] = text(c.resource);
      return leaf.labels[0] != nullptr;
  }
  return true;
}

bool CalibreConnectActivity::freeze(void* raw, ListBandPresentation& frame, const XpUiCommand& c, XpUiRect clip) {
  auto& labels = *static_cast<Labels*>(raw);
  SleepListLeaf leaf;
  return describe(raw, c, leaf) && freezeListLeaf(labels.activity.renderer, frame, c, clip, leaf);
}

bool CalibreConnectActivity::replay(void* raw, PresentationSource::Use use, void* context, DetachedRows* rows,
                                    bool repeat) {
  auto& self = *static_cast<CalibreConnectActivity*>(raw);
  const auto& shown = self.presented;
  if (self.renderer.presentationSource() != &shown.receipt.source) return false;
  auto commands = makeUniqueNoThrow<XpUiCommand[]>(14);
  if (!commands) return false;
  const XpUiBuffer buffer{commands.get(), nullptr, 14, 0};
  XpUiScene scene{};
  if (!xp_ui_network_calibre_view(&shown.state, &shown.layout, shown.now, &buffer, &scene) ||
      scene.command_count != shown.receipt.commands)
    return false;
  Labels labels{self, shown};
  if (repeat && rows) return captureNetworkSleepList(self.renderer, scene, shown.receipt, &labels, describe, *rows);
  auto frame = makeUniqueNoThrow<ListBandPresentation>(self.renderer, scene);
  if (!frame) return false;
  frame->replay(shown.receipt);
  auto bindings = self.rustResources();
  bindings.context = &labels;
  if (!frame->prepare(bindings, freeze, true) || !frame->reproducesOriginal()) return false;
  return ListBandPresentation::deliver(std::move(frame), use, context, rows);
}
#endif
void CalibreConnectActivity::render(RenderLock&&) {
  XpUiRect region{};
#if FREEINK_BAND_ONLY
  const auto previous = ListBandPresentation::previousProgress(renderer, presented.receipt);
#endif
  bool painted = false;
  const auto progressRegion = [&]() -> XpUiRect {
    const auto& m = UITheme::getInstance().getMetrics();
    const int y = m.topPadding + m.headerHeight + m.tabBarHeight + 12 * m.verticalSpacing +
                  2 * renderer.getTextHeight(UI_12_FONT_ID) + 3 * renderer.getLineHeight(UI_10_FONT_ID);
    return {0, int16_t(y), int16_t(renderer.getScreenWidth()), int16_t(renderer.getScreenHeight() - y)};
  };
  XpUiScene scene{};
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  std::unique_ptr<ListBandPresentation> bands;
  std::unique_ptr<Presented> next;
#endif
  {
    ResourceLock lock(*this);
    std::string().swap(paintingUploadLabel);
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
    if (display.usesBandPath()) {
      forgetListPresentation();
      extendedTransferLabels.reset();
      ::new (&commands) Commands;
      next = makeUniqueNoThrow<Presented>();
    }
    const bool built = next ? buildCalibreScene(scene, next->layout, next->now) : buildRustScene(scene);
#else
    const bool built = buildRustScene(scene);
#endif
    if (built) {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
      if (next && captureLabels(*next, scene)) {
        next->state = renderingState;
        next->receipt.source = {this, replay};
        next->receipt.commands = scene.command_count;
        Labels labels{*this, *next};
        auto bindings = rustResources();
        bindings.context = &labels;
        bands = makeUniqueNoThrow<ListBandPresentation>(renderer, scene);
        if (bands) {
          bands->record(next->receipt);
          if (!bands->prepare(bindings, freeze, true) || !bands->install()) bands.reset();
        }
      }
#endif
      scene.refresh = XP_UI_NONE;
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
      if (bands) {
#if FREEINK_BAND_ONLY
        if (display.supportsProgressWindow() && renderingState.phase == XP_UI_CALIBRE_RUNNING) {
          region = progressRegion();
          if (!bands->progressWindow(region, previous)) region = {};
        }
#endif
        for (unsigned i = 0; i < scene.command_count; ++i)
          if (scene.commands[i].resource == XP_UI_CALIBRE_PROGRESS)
            BaseTheme::logProgressBar(renderingState.received, renderingState.total);
        publishRustScene(scene);
        painted = true;
      } else
#endif
      {
#if !FREEINK_BAND_ONLY
        const auto visit = renderingState.phase == XP_UI_CALIBRE_RUNNING ? activityManager.visit() : 0;
        if (visit && visit == serverScreenVisit) {
          region = progressRegion();
        }
        painted = drawProgressWindow(scene, rustResources(), region);
        serverScreenVisit = painted ? visit : 0;
        if (painted)
          publishRustScene(scene);
        else
          rejectRustScene();
#else
        painted = paintRustScene(scene);
#endif
      }
    } else {
      rejectRustScene();
    }
    std::string().swap(paintingUploadLabel);
  }
  if (painted) {
    if (region.h)
      renderer.displayWindow(region.x, region.y, region.w, region.h);
    else
      renderer.displayBuffer();
  }
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (bands) {
    bands->publishRecord();
    if (renderer.presentationSource() == &next->receipt.source) {
      ::new (&presented) Presented(*next);
      renderer.publishPresentation(&presented.receipt.source);
    } else {
      extendedTransferLabels.reset();
    }
    LOG_INF("FBF", "%s bands=%u", name.c_str(), bands->bands());
  } else {
    extendedTransferLabels.reset();
  }
#endif
}
XpUiPaint CalibreConnectActivity::rustResources() {
  return {this, nullptr, nullptr,
          [](void*, uint32_t handle, uint32_t generation) -> uint8_t {
            return generation == 1 && (handle == XP_UI_NETWORK_HEADER || handle == XP_UI_NETWORK_FOOTER ||
                                       (handle >= XP_UI_CALIBRE_SUBHEADER && handle <= XP_UI_CALIBRE_COMPLETED_TEXT));
          },
          [](void* context, const XpGlyphTarget*, const XpUiCommand* command, XpUiRect clip) {
            auto& self = *static_cast<CalibreConnectActivity*>(context);
            const auto& r = command->rect;
            using networkui::Kind;
            networkui::Resource resource{Kind::Text};
            switch (command->resource) {
              case XP_UI_NETWORK_HEADER:
                resource = {Kind::Header, {tr(STR_CALIBRE_WIRELESS)}};
                break;
              case XP_UI_NETWORK_FOOTER: {
                resource = {Kind::Footer, {tr(STR_EXIT), "", "", ""}};
                break;
              }
              case XP_UI_CALIBRE_SUBHEADER: {
                const auto label = std::string(tr(STR_IP_ADDRESS_PREFIX)) + self.connectedIP;
                networkui::paint(self.renderer, self.mappedInput, *command, clip,
                                 {Kind::Subheader, {self.connectedSSID.c_str(), label.c_str()}});
                return;
              }
              case XP_UI_CALIBRE_PROGRESS:
                BaseTheme::logProgressBar(self.renderingState.received, self.renderingState.total);
                networkui::progress(self.renderer, r, self.renderingState.received, self.renderingState.total);
                std::string().swap(self.paintingUploadLabel);
                return;
              case XP_UI_CALIBRE_RECEIVING_TEXT: {
                auto& label = self.paintingUploadLabel;
                std::string(tr(STR_CALIBRE_RECEIVING)).swap(label);
                if (!self.currentUploadName.empty()) {
                  label += ": " + self.currentUploadName;
                  label =
                      self.renderer.truncatedText(SMALL_FONT_ID, label.c_str(), r.w - r.x * 2, EpdFontFamily::REGULAR);
                }
                resource.labels[0] = label.c_str();
                break;
              }
              case XP_UI_CALIBRE_COMPLETED_TEXT: {
                std::string msg = std::string(tr(STR_CALIBRE_RECEIVED)) + self.lastCompleteName;
                msg = self.renderer.truncatedText(SMALL_FONT_ID, msg.c_str(), r.w - r.x * 2, EpdFontFamily::REGULAR);
                networkui::paint(self.renderer, self.mappedInput, *command, clip, {Kind::Text, {msg.c_str()}});
                return;
              }
              default:
                resource.labels[0] = text(command->resource);
                break;
            }
            networkui::paint(self.renderer, self.mappedInput, *command, clip, resource);
          }};
}
