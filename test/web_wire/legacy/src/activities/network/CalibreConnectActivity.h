#pragma once
#include <freertos/FreeRTOS.h>
#include <freertos/semphr.h>
#include <xp_ui_network.h>

#include <memory>
#include <optional>
#include <string>

#include "activities/RustActivityAdapter.h"
#include "network/CrossPointWebServer.h"
class CalibreConnectActivity final : public RustActivityAdapter {
  XpUiCalibreState model{}, renderingState{};
#if !FREEINK_BAND_ONLY
  uint32_t serverScreenVisit = 0;
#endif
  using Commands = XpUiCommand[14];
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  struct Presented {
    ListBandPresentation::Receipt receipt;
    XpUiCalibreLayout layout;
    XpUiCalibreState state;
    uint32_t now;
    size_t completedOffset;
    char ssid[33], address[64], transfer[220];
  };
  static_assert(sizeof(Presented) <= sizeof(Commands));
  union {
    Commands commands{};
    Presented presented;
  };
#else
  Commands commands{};
#endif
  std::unique_ptr<CrossPointWebServer> webServer;
  std::string connectedIP, connectedSSID, currentUploadName, lastCompleteName;
  // Keep the original label lifetime through progress-bar painting.
  std::string paintingUploadLabel;
  std::unique_ptr<char[]> extendedTransferLabels;
  StaticSemaphore_t resourceMutexStorage{};
  SemaphoreHandle_t resourceMutex = xSemaphoreCreateMutexStatic(&resourceMutexStorage);
  class ResourceLock {
    SemaphoreHandle_t mutex;

   public:
    explicit ResourceLock(CalibreConnectActivity& self) : mutex(self.resourceMutex) {
      xSemaphoreTake(mutex, portMAX_DELAY);
    }
    ~ResourceLock() { xSemaphoreGive(mutex); }
    ResourceLock(const ResourceLock&) = delete;
    ResourceLock& operator=(const ResourceLock&) = delete;
  };
  struct CallContext {
    CalibreConnectActivity& activity;
    std::optional<CrossPointWebServer::WsUploadStatus> upload;
  };
  void run(XpUiNetworkEvent, bool value = false);
  static uint32_t service(void*, uint32_t, uint32_t);
  static void publish(void*, const XpUiCalibreState*, uint32_t);
  static void upload(void*, XpUiCalibreUpload*);
  static const char* text(uint32_t);
  void onWifiSelectionComplete(bool connected);
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  struct Labels;
  bool captureLabels(Presented&, const XpUiScene&);
  static bool describe(void*, const XpUiCommand&, SleepListLeaf&);
  static bool freeze(void*, ListBandPresentation&, const XpUiCommand&, XpUiRect);
  static bool replay(void*, PresentationSource::Use, void*, DetachedRows*, bool);
#endif
  bool buildCalibreScene(XpUiScene&, XpUiCalibreLayout&, uint32_t&);
  bool buildRustScene(XpUiScene&) override;
  bool rustSceneCurrent() const override;
  XpUiPaint rustResources() override;

 public:
  explicit CalibreConnectActivity(GfxRenderer& renderer, MappedInputManager& input)
      : RustActivityAdapter("CalibreConnect", renderer, input) {}
  void onEnter() override;
  void onExit() override;
  void loop() override;
  void render(RenderLock&&) override;
  bool skipLoopDelay() override { return webServer && webServer->isRunning(); }
  bool preventAutoSleep() override { return webServer && webServer->isRunning(); }
};
