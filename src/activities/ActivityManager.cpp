#include "ActivityManager.h"

#include <BlePageTurner.h>
#include <BoardConfig.h>
#include <FontCacheManager.h>
#include <FsHelpers.h>
#include <HalDisplay.h>
#include <HalPowerManager.h>
#include <HalStorage.h>
#include <Logging.h>
#include <VectorFontSupport.h>
#if CROSSPOINT_VECTOR_FONTS
#include "SdCardFontSystem.h"
#include "components/UiAppHelpers.h"
#endif

#include <cstring>

#include "CrossPointSettings.h"
#include "HapticFeedback.h"
#include "RenderLock.h"
#include "RustAppResources.h"
#include "boot_sleep/SleepFrame.h"
#include "components/HeaderBackTapTarget.h"
#include "components/UITheme.h"
#include "fontIds.h"
#include "reader/RustEpubResources.h"

static portMUX_TYPE activityManagerSpinlock = portMUX_INITIALIZER_UNLOCKED;
static portMUX_TYPE appModelSpinlock = portMUX_INITIALIZER_UNLOCKED;

namespace {
XpAppText text(const std::string& value) { return {reinterpret_cast<const uint8_t*>(value.data()), value.size()}; }
bool send(const XpAppEvent& event) { return xp_app_event(&event) == XP_APP_ACCEPTED; }
void navigate(const XpAppLaunch& launch) {
  XpAppEvent event{.kind = XP_APP_NAVIGATE};
  event.value.navigate = launch;
  if (!send(event)) LOG_ERR("ACT", "Cannot create activity kind=%u", launch.kind);
}
}  // namespace

ActivityManager::ActivityManager(GfxRenderer& renderer, MappedInputManager& mappedInput)
    : renderer(renderer), mappedInput(mappedInput), renderingMutex(xSemaphoreCreateMutex()) {
  assert(renderingMutex != nullptr && "Failed to create rendering mutex");
}
ActivityManager::~ActivityManager() { assert(false); }

extern "C" void* xp_platform_render_lock(void) {
  const auto mutex = activityManager.renderingMutex;
  const bool locked = xSemaphoreTake(mutex, portMAX_DELAY) == pdTRUE;
  assert(locked && "Blocking render lock acquisition failed");
  return mutex;
}

extern "C" void* xp_platform_render_try_lock(void) {
  const auto mutex = activityManager.renderingMutex;
  return xSemaphoreTake(mutex, 0) == pdTRUE ? mutex : nullptr;
}

extern "C" uint8_t xp_platform_render_owned(void) {
  return xSemaphoreGetMutexHolder(activityManager.renderingMutex) == xTaskGetCurrentTaskHandle();
}

extern "C" void xp_platform_render_unlock(void* lock) { xSemaphoreGive(static_cast<SemaphoreHandle_t>(lock)); }

extern "C" void xp_platform_model_lock(void) { taskENTER_CRITICAL(&appModelSpinlock); }

extern "C" void xp_platform_model_unlock(void) { taskEXIT_CRITICAL(&appModelSpinlock); }

extern "C" void xp_platform_notify_render(void) {
  if (activityManager.renderTaskHandle) activityManager.notifyRenderTask();
}

void ActivityManager::begin(const XpAppRuntime& leaves) {
  static XpAppRuntime runtime = leaves;
  runtime.render_lock = xp_platform_render_lock;
  runtime.render_try_lock = xp_platform_render_try_lock;
  runtime.render_owned_by_current_task_retire_p18 = xp_platform_render_owned;
  runtime.render_unlock = xp_platform_render_unlock;
  runtime.model_lock = xp_platform_model_lock;
  runtime.model_unlock = xp_platform_model_unlock;
  runtime.notify_render = xp_platform_notify_render;
  const XpAppPlatform platform{&rustAppResources(renderer, mappedInput), &runtime,
                               &rustEpubResources(renderer, mappedInput)};
  const auto status = xp_app_init(&platform, &compatibility);
  assert(status == XP_APP_OK && "Failed to initialize Rust application");
#if defined(configNUM_CORES) && configNUM_CORES > 1
  constexpr BaseType_t renderTaskCore = 1;
#else
  constexpr BaseType_t renderTaskCore = 0;
#endif
#if CROSSPOINT_VECTOR_FONTS
  // FreeType rasterization runs on this task, and the deepest observed chain
  // is a glyph fault DURING LAYOUT: expat + parser + line-layout frames
  // (~3.5KB on Xtensa) with the scan converter's FT_RENDER_POOL_SIZE (4KB)
  // stack-resident band pool on top — a measured ~8KB peak that trips the
  // canary on an 8KB stack. Vector-font boards all have PSRAM-class RAM.
  constexpr uint32_t renderTaskStackBytes = 16384;
#else
  constexpr uint32_t renderTaskStackBytes = 10240;
#endif
  xTaskCreatePinnedToCore(&renderTaskTrampoline, "ActivityManagerRender",
                          renderTaskStackBytes,  // Stack size
                          this,                  // Parameters
                          1,                     // Priority
                          &renderTaskHandle,     // Task handle
                          renderTaskCore  // Keep long renders/cover decodes off CPU 0's idle watchdog when available
  );
  assert(renderTaskHandle != nullptr && "Failed to create render task");
}

void ActivityManager::renderTaskTrampoline(void* param) { static_cast<ActivityManager*>(param)->renderTaskLoop(); }
void ActivityManager::renderTaskLoop() {
  registerLogRenderTask();
  while (true) {
    const auto requests = ulTaskNotifyTake(pdTRUE, portMAX_DELAY);
    while (UITheme::getInstance().themeChangePending()) vTaskDelay(1);
    {
      RenderLock lock;
      HalPowerManager::Lock powerLock;
      display.setInverted(SETTINGS.screenInverted != 0);
      XpAppRenderToken token{&lock};
      renderRequested(&token, requests);
      TaskHandle_t waiter = nullptr;
      taskENTER_CRITICAL(&activityManagerSpinlock);
      waiter = waitingTaskHandle;
      waitingTaskHandle = nullptr;
      taskEXIT_CRITICAL(&activityManagerSpinlock);
      if (waiter) xTaskNotify(waiter, 1, eIncrement);
    }
    drainLogs();
  }
}

void ActivityManager::loop() {
#if CROSSPOINT_VECTOR_FONTS
  if (sdFontSystem.usesUiVector()) {
    RenderLock lock(RenderLock::Mode::Try);
    if (lock.ownsLock() && sdFontSystem.recoverUiFont(renderer)) {
      refreshSharedUiThemeTokens(makeUiTarget(renderer));
      requestUpdate();
    }
  }
#endif
  xp_app_loop();
}
void ActivityManager::popActivity() { send({.kind = XP_APP_POP}); }
void ActivityManager::goToFileTransfer() { navigate({.kind = XP_APP_FILE_TRANSFER}); }
void ActivityManager::goToJoinNetwork() {
  XpAppLaunch launch{.kind = XP_APP_FILE_TRANSFER};
  launch.value.transfer_join_network = 1;
  navigate(launch);
}
void ActivityManager::goToSettings(SettingsSection section) {
  XpAppLaunch launch{.kind = XP_APP_SETTINGS};
  launch.value.settings_section = static_cast<uint8_t>(section);
  navigate(launch);
}
// cppcheck-suppress passedByValue // Preserve the public by-value path signature.
void ActivityManager::goToFileBrowser(std::string path) {
  XpAppLaunch launch{.kind = XP_APP_FILES};
  launch.value.file_path = text(path);
  navigate(launch);
}
void ActivityManager::goToLibrary() { navigate({.kind = XP_APP_LIBRARY}); }
void ActivityManager::goToBrowser() { navigate({.kind = XP_APP_OPDS_PICKER}); }
void ActivityManager::goToPlugins() { navigate({.kind = XP_APP_PLUGINS}); }
void ActivityManager::goToReader(std::string path, bool fastInitial) {
  XpAppLaunch launch{.kind = XP_APP_READER};
  launch.value.reader = {text(path), static_cast<uint8_t>(fastInitial)};
  navigate(launch);
}
void ActivityManager::goToSleep(bool fromTimeout) {
  XpAppEvent event{.kind = XP_APP_SLEEP_REQUESTED};
  event.value.sleep_from_timeout = fromTimeout;
  [[maybe_unused]] const bool accepted = send(event);
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (!accepted && display.usesBandPath() && Storage.exists(SLEEP_FRAME_FILE)) Storage.remove(SLEEP_FRAME_FILE);
#endif
}
void ActivityManager::goToBoot() { navigate({.kind = XP_APP_BOOT}); }
void ActivityManager::goToFullScreenMessage(const std::string& message, EpdFontFamily::Style style) {
  XpAppLaunch launch{.kind = XP_APP_MESSAGE};
  const XpAppMessageLaunch data{text(message), static_cast<uint8_t>(style), UI_10_FONT_ID};
  launch.value.message = &data;
  navigate(launch);
}
void ActivityManager::goToCrashReport() { navigate({.kind = XP_APP_CRASH}); }
void ActivityManager::goHome(HomeMenuItem menu, bool clean) {
  XpAppEvent event{.kind = XP_APP_HOME_REQUESTED};
  event.value.home = {static_cast<uint8_t>(menu), static_cast<uint8_t>(clean)};
  if (!send(event)) LOG_ERR("ACT", "OOM: Home activity");
}
bool ActivityManager::preventAutoSleep() const { return facts().prevent_sleep != 0; }
bool ActivityManager::requiresExclusiveStorageLoop() const { return facts().exclusive_storage != 0; }
bool ActivityManager::isReaderActivity() const { return facts().reader_in_stack != 0; }
bool ActivityManager::isForegroundReader() const { return facts().foreground_reader != 0; }
bool ActivityManager::isRemoteReaderContext() const { return facts().remote_context != 0; }
bool ActivityManager::isForegroundHomeShown() const { return facts().foreground_home_shown != 0; }
HomeButtonAction ActivityManager::homeButtonAction() const {
  return compatibility.home_action ? static_cast<HomeButtonAction>(compatibility.home_action())
                                   : HomeButtonAction::Ignore;
}
bool ActivityManager::remoteClick(RemoteButton button) {
  XpAppEvent event{.kind = XP_APP_REMOTE_CLICK};
  event.value.remote_button = static_cast<uint8_t>(button);
  return send(event);
}
bool ActivityManager::remoteTurn(bool forward, bool chapter) {
  XpAppEvent event{.kind = XP_APP_REMOTE_TURN};
  event.value.remote_turn = {static_cast<uint8_t>(forward), static_cast<uint8_t>(chapter)};
  return send(event);
}
bool ActivityManager::remoteShortcut(bool menu) {
  XpAppEvent event{.kind = XP_APP_REMOTE_SHORTCUT};
  event.value.reader_menu = menu;
  return send(event);
}
bool ActivityManager::handleForcedRefresh() { return send({.kind = XP_APP_FORCED_REFRESH}); }
ScreenshotInfo ActivityManager::getScreenshotInfo() const {
  ScreenshotInfo info;
  if (compatibility.screenshot_info)
    compatibility.screenshot_info(
        [](void* context, const XpAppScreenshot* view) {
          auto& info = *static_cast<ScreenshotInfo*>(context);
          info.readerType = static_cast<ScreenshotInfo::ReaderType>(view->reader_type);
          memcpy(info.title, view->title, sizeof(info.title));
          info.spineIndex = view->spine;
          info.currentPage = view->current_page;
          info.totalPages = view->total_pages;
          info.progressPercent = view->progress_percent;
          info.endProgressPercent = view->end_progress_percent;
        },
        &info);
  return info;
}
void ActivityManager::prepareForSleep() { send({.kind = XP_APP_PREPARE_SLEEP}); }
void ActivityManager::requestUpdate(bool immediate) {
  XpAppEvent event{.kind = XP_APP_RENDER_REQUESTED};
  event.value.render_immediate = immediate;
  send(event);
}
void ActivityManager::requestUpdateAndWait() {
  if (!renderTaskHandle) {
    return;
  }

  // Atomic section to perform checks
  taskENTER_CRITICAL(&activityManagerSpinlock);
  auto currTaskHandler = xTaskGetCurrentTaskHandle();
  auto mutexHolder = xSemaphoreGetMutexHolder(renderingMutex);
  bool isRenderTask = (currTaskHandler == renderTaskHandle);
  bool alreadyWaiting = (waitingTaskHandle != nullptr);
  bool holdingRenderLock = (mutexHolder == currTaskHandler);
  if (!alreadyWaiting && !isRenderTask && !holdingRenderLock) {
    waitingTaskHandle = currTaskHandler;
  }
  taskEXIT_CRITICAL(&activityManagerSpinlock);

  // Render task cannot call requestUpdateAndWait() or it will cause a deadlock
  assert(!isRenderTask && "Render task cannot call requestUpdateAndWait()");

  // There should never be the case where 2 tasks are waiting for a render at the same time
  assert(!alreadyWaiting && "Already waiting for a render to complete");

  // Cannot call while holding RenderLock or it will cause a deadlock
  assert(!holdingRenderLock && "Cannot call requestUpdateAndWait() while holding RenderLock");

  notifyRenderTask();
  ulTaskNotifyTake(pdTRUE, portMAX_DELAY);
}

// RenderLock

RenderLock::RenderLock(Mode mode) {
  isLocked = xSemaphoreTake(activityManager.renderingMutex, mode == Mode::Try ? 0 : portMAX_DELAY) == pdTRUE;
  assert((mode == Mode::Try || isLocked) && "Blocking render lock acquisition failed");
}

RenderLock::RenderLock(Activity&) : RenderLock(Mode::Blocking) {}

RenderLock::~RenderLock() {
  if (isLocked) {
    xSemaphoreGive(activityManager.renderingMutex);
    isLocked = false;
  }
}

void RenderLock::unlock() {
  if (isLocked) {
    xSemaphoreGive(activityManager.renderingMutex);
    isLocked = false;
  }
}

/**
 *
 * Checks if renderingMutex is busy.
 *
 * @return true if renderingMutex is busy, otherwise false.
 *
 */
bool RenderLock::heldByCaller() {
  auto mutex = activityManager.renderingMutex;
  return mutex && xSemaphoreGetMutexHolder(mutex) == xTaskGetCurrentTaskHandle();
}

bool RenderLock::peek() { return xQueuePeek(activityManager.renderingMutex, NULL, 0) != pdTRUE; };

[[gnu::always_inline]] inline void ActivityManager::notifyRenderTask() {
#ifdef ENABLE_SERIAL_CONTROL
  ++controlRequested;
#endif
  xTaskNotify(renderTaskHandle, 1, eIncrement);
}

[[gnu::always_inline]] inline void ActivityManager::renderRequested(XpAppRenderToken* token,
                                                                    [[maybe_unused]] uint32_t requests) {
  xp_app_render(token);
#ifdef ENABLE_SERIAL_CONTROL
  // Count only notifications consumed by this pass, even if more arrived during paint.
  controlCompleted += requests;
#endif
}
