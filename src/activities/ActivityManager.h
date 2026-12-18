#pragma once

#include <freertos/FreeRTOS.h>
#include <freertos/semphr.h>
#include <freertos/task.h>
#include <xp_app.h>
#include <xp_settings_shell.h>

#ifdef ENABLE_SERIAL_CONTROL
#include <atomic>
#endif
#include <cassert>
#include <memory>
#include <string>

#include "GfxRenderer.h"
#include "MappedInputManager.h"
#include "settings/SettingsSection.h"
#include "util/ScreenshotInfo.h"

class Activity;    // forward declaration
class RenderLock;  // forward declaration

enum class HomeMenuItem { NONE, FILE_BROWSER, LIBRARY, OPDS_BROWSER, FILE_TRANSFER, SETTINGS_MENU };

// Compatibility facade. Rust owns activities, pending transitions, and visit state.
class ActivityManager {
  friend class RenderLock;
  friend void xp_settings_shell_metrics(XpUiUtilityFacts*, XpUiSettingsLayout*);
  friend void xp_settings_shell_paint(const XpUiCommand*, const char*);

 protected:
  GfxRenderer& renderer;
  MappedInputManager& mappedInput;
  // Task to render and display the activity
  TaskHandle_t renderTaskHandle = nullptr;
  static void renderTaskTrampoline(void* param);
  [[noreturn]] virtual void renderTaskLoop();

  // Set by requestUpdateAndWait(); read and cleared by the render task after render completes.
  // Note: only one waiting task is supported at a time
  TaskHandle_t waitingTaskHandle = nullptr;

  // Mutex to protect rendering operations from race conditions
  // Must only be used via RenderLock
  SemaphoreHandle_t renderingMutex = nullptr;

  XpAppCompatibility compatibility{};
  XpAppFacts facts() const { return compatibility.activity_facts ? compatibility.activity_facts() : XpAppFacts{}; }

 public:
  explicit ActivityManager(GfxRenderer& renderer, MappedInputManager& mappedInput);
  ~ActivityManager();

  void begin(const XpAppRuntime& runtime);
  void loop();

  // Will replace currentActivity and drop all activities on stack
  void replaceActivity(std::unique_ptr<Activity>&& newActivity);

  // goTo... functions are convenient wrapper for replaceActivity()
  void goToFileTransfer();
  void goToJoinNetwork();  // File Transfer straight into Join Network (post heap-defrag reboot)
  void goToUsbDrive();
  // openSection jumps straight into one group (End = the section list).
  void goToSettings(SettingsSection openSection = SettingsSection::End);
  void goToFileBrowser(std::string path = {});
  void goToLibrary();
  void goToBrowser();
  void goToPlugins();
  void goToReader(std::string path, bool allowFastInitialRefresh = false);
  void goToSleep(bool fromTimeout = false);
  void goToBoot();
  void goToFullScreenMessage(std::string message, EpdFontFamily::Style style = EpdFontFamily::REGULAR);
  void goToCrashReport();
  void goHome(HomeMenuItem initialMenuItem = HomeMenuItem::NONE, bool cleanInitialRefresh = false);

  // This will move current activity to stack instead of deleting it
  bool pushActivity(std::unique_ptr<Activity>&& activity);
  bool pushTextSettings();

  // Remove the currentActivity, returning the last one on stack
  // Note: if popActivity() on last activity on the stack, we will goHome()
  void popActivity();

  bool preventAutoSleep() const;
  bool requiresExclusiveStorageLoop() const;
  bool isReaderActivity() const;
  // BLE scene queries. The remote adapters below are HOST-RETIRE fixture debt;
  // shipping delivery constructs events in Rust (app/ble_ports.rs).
  bool isForegroundReader() const;
  bool isRemoteReaderContext() const;
  bool remoteClick(RemoteButton button);
  // Home is in front and has painted a frame of its own (not one left from the screen before).
  bool isForegroundHomeShown() const;
  uint32_t visit() const { return facts().visit; }
  HomeButtonAction homeButtonAction() const;
  bool remoteTurn(bool forward, bool chapter);
  // A remote button mapped to the reader menu (true) or to a new clipping (false).
  bool remoteShortcut(bool readerMenu);
  bool handleForcedRefresh();
  ScreenshotInfo getScreenshotInfo() const;
  void prepareForSleep();

  // If immediate is true, the update will be triggered immediately.
  // Otherwise, it will be deferred until the end of the current loop iteration.
  void requestUpdate(bool immediate = false);

  // Trigger a render and block until it completes.
  // Must NOT be called from the render task or while holding a RenderLock.
  void requestUpdateAndWait();
#ifdef ENABLE_SERIAL_CONTROL
  struct ControlState {
    char activity[48]{};
    ScreenshotInfo reader{};
    uint32_t requested = 0;
    uint32_t completed = 0;
    uint8_t orientation = 0;
    bool available = false;
    bool busy = true;
  };
  void getControlState(ControlState& state) const;
#endif

 private:
#ifdef ENABLE_SERIAL_CONTROL
  std::atomic<uint32_t> controlRequested{0};
  std::atomic<uint32_t> controlCompleted{0};
#endif
  void notifyRenderTask();
  void renderRequested(XpAppRenderToken* token, uint32_t requests);
};

extern ActivityManager activityManager;  // singleton, to be defined in main.cpp
