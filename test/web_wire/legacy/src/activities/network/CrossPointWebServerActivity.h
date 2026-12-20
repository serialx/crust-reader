#pragma once
#include <freertos/FreeRTOS.h>
#include <freertos/semphr.h>
#include <xp_ui_network.h>

#include <array>
#include <memory>
#include <optional>
#include <string>

#include "NetworkModeSelectionActivity.h"
#include "activities/RustActivityAdapter.h"
#include "network/CrossPointWebServer.h"
class CrossPointWebServerActivity final : public RustActivityAdapter {
  XpUiWebState model{}, renderingState{};
  using Commands = std::array<XpUiCommand, 16>;
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  struct Presented {
    ListBandPresentation::Receipt receipt;
    XpUiWebLayout layout;
    XpUiWebState state;
    char ssid[33], ip[16];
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
  std::string connectedIP, connectedSSID;
  std::optional<std::string> wifiConfig, primaryUrl, alternateUrl;
  uint8_t cancelLatch = 0;
  bool runningPolicy = false;
  StaticSemaphore_t resourceMutexStorage{};
  SemaphoreHandle_t resourceMutex = xSemaphoreCreateMutexStatic(&resourceMutexStorage);
  class ResourceLock {
    SemaphoreHandle_t mutex;

   public:
    explicit ResourceLock(CrossPointWebServerActivity& self) : mutex(self.resourceMutex) {
      xSemaphoreTake(mutex, portMAX_DELAY);
    }
    ~ResourceLock() { xSemaphoreGive(mutex); }
    ResourceLock(const ResourceLock&) = delete;
    ResourceLock& operator=(const ResourceLock&) = delete;
  };
  struct CallContext;
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  static bool replay(void*, PresentationSource::Use, void*, DetachedRows*, bool);
  struct Labels;
  static bool describe(void*, const XpUiCommand&, SleepListLeaf&);
  static bool freeze(void*, ListBandPresentation&, const XpUiCommand&, XpUiRect);
#endif
  void run(uint8_t event, uint8_t value = 0);
  static uint32_t service(void*, uint32_t, uint32_t);
  void onNetworkModeSelected(NetworkMode);
  void onWifiSelectionComplete(bool);
  bool buildWebScene(XpUiScene&, XpUiWebLayout&);
  bool buildRustScene(XpUiScene&) override;
  bool rustSceneCurrent() const override;
  XpUiPaint rustResources() override;

 public:
  explicit CrossPointWebServerActivity(GfxRenderer& r, MappedInputManager& i, bool startInJoinNetwork = false)
      : RustActivityAdapter("CrossPointWebServer", r, i) {
    model.start_in_join = startInJoinNetwork;
  }
  void onEnter() override;
  void onExit() override;
  void loop() override;
  void render(RenderLock&&) override;
  bool skipLoopDelay() override { return webServer && webServer->isRunning(); }
  bool preventAutoSleep() override { return webServer && webServer->isRunning(); }
};
