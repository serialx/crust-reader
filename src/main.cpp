#include <Arduino.h>
#include <BitmapHelpers.h>
#include <BlePageTurner.h>
#include <BoardConfig.h>
#include <Branding.h>
#include <Epub.h>
#include <FontCacheManager.h>
#include <GfxRenderer.h>
#include <HalClock.h>
#include <HalDisplay.h>
#include <HalFrontlight.h>
#include <HalGPIO.h>
#include <HalMemory.h>
#include <HalPowerManager.h>
#include <HalStorage.h>
#include <HalSystem.h>
#include <HalTiltSensor.h>
#include <I18n.h>
#include <Logging.h>
#include <SPI.h>
#include <TrustedTime.h>
#include <VectorFontSupport.h>
#include <WiFi.h>
#include <XteinkDetect.h>
#include <ZipFile.h>
#ifdef CROSSPOINT_PACKED_BUILTIN_FONTS
#include <BuiltinFontsShared.generated.h>
#else
// Builds and runs, but without the shared tables and compact glyph records.
#warning "share_builtin_tables.py did not run; built-in fonts are unpacked and use more flash"
#include <builtinFonts/all.h>
#endif
#include <esp_heap_caps.h>
#include <esp_wifi.h>
#if FREEINK_MCU_C61
// C61 lacks the ROM mz_crc32 symbol used by the startup check.
#include <MinizConfig.h>
#else
#include <miniz.h>
#endif
#include <time.h>
#include <xp_ffi.h>

#include <atomic>
#include <cstdarg>
#include <cstring>
#include <iterator>
#include <memory>
#include <new>
#include <optional>

#include "CrossPointSettings.h"
#include "CrossPointState.h"
#include "KOReaderCredentialStore.h"
#include "LcpPassphraseStore.h"
#include "MappedInputManager.h"
#include "OpdsServerStore.h"
#include "OpdsTokenStore.h"
#include "RecentBooksStore.h"
#include "SdCardFontSystem.h"
#include "WifiCredentialStore.h"
#include "activities/Activity.h"
#include "activities/ActivityManager.h"
#include "activities/boot_sleep/SleepFrame.h"
#include "activities/reader/ReaderSleepPage.h"
#include "activities/settings/SdFirmwareUpdateActivity.h"
#include "components/HeaderBackTapTarget.h"
#include "components/ResidentImageFrame.h"
#include "components/UITheme.h"
#include "components/UiAppHelpers.h"
#include "fontIds.h"
#include "platform/UsbSerialJtagHandoff.h"
#include "sync/SyncEngine.h"
#include "util/ButtonNavigator.h"
#include "util/PluginEvents.h"
#include "util/PowerButtonInput.h"
#include "util/ScreenshotUtil.h"
#include "util/SerialScreenshot.h"
#include "util/SlideSwitch.h"
#include "util/Timezones.h"

#if CROSSPOINT_VECTOR_FONTS
// Rendering (incl. FreeType TTF rasterization) runs on the Arduino loop task.
// The default 8 KB stack overflows inside FreeType's FT_Open_Face / variable-font
// parsing. This runtime override applies even with the prebuilt (dio_opi) core,
// where CONFIG_ARDUINO_LOOP_STACK_SIZE from sdkconfig is baked in and ignored.
// Vector-font boards only: without TTF the stock loop stack has always sufficed,
// and non-PSRAM boards need the 16KB back in DRAM.
SET_LOOP_TASK_STACK_SIZE(24 * 1024)
#endif

GfxRenderer renderer(display);
MappedInputManager mappedInputManager(gpio, renderer);
ActivityManager activityManager(renderer, mappedInputManager);
SdCardFontSystem sdFontSystem;
FontCacheManager fontCacheManager(renderer.getFontMap());
static unsigned long allowSleepAt = 0;

// Fonts
EpdFont notosans14RegularFont(&notosans_14_regular);
EpdFont notosans14BoldFont(&notosans_14_bold);
EpdFont notosans14ItalicFont(&notosans_14_italic);
EpdFont notosans14BoldItalicFont(&notosans_14_bolditalic);
EpdFontFamily notosans14FontFamily(14, &notosans14RegularFont, &notosans14BoldFont, &notosans14ItalicFont,
                                   &notosans14BoldItalicFont);
#ifndef OMIT_FONTS
EpdFont notosans12RegularFont(&notosans_12_regular);
EpdFont notosans12BoldFont(&notosans_12_bold);
EpdFont notosans12ItalicFont(&notosans_12_italic);
EpdFont notosans12BoldItalicFont(&notosans_12_bolditalic);
EpdFontFamily notosans12FontFamily(12, &notosans12RegularFont, &notosans12BoldFont, &notosans12ItalicFont,
                                   &notosans12BoldItalicFont);
EpdFont notosans16RegularFont(&notosans_16_regular);
EpdFont notosans16BoldFont(&notosans_16_bold);
EpdFont notosans16ItalicFont(&notosans_16_italic);
EpdFont notosans16BoldItalicFont(&notosans_16_bolditalic);
EpdFontFamily notosans16FontFamily(16, &notosans16RegularFont, &notosans16BoldFont, &notosans16ItalicFont,
                                   &notosans16BoldItalicFont);
EpdFont notosans18RegularFont(&notosans_18_regular);
EpdFont notosans18BoldFont(&notosans_18_bold);
EpdFont notosans18ItalicFont(&notosans_18_italic);
EpdFont notosans18BoldItalicFont(&notosans_18_bolditalic);
EpdFontFamily notosans18FontFamily(18, &notosans18RegularFont, &notosans18BoldFont, &notosans18ItalicFont,
                                   &notosans18BoldItalicFont);

#endif  // OMIT_FONTS

EpdFont smallFont(&ubuntu_8_regular);
EpdFontFamily smallFontFamily(8, &smallFont);

EpdFont ui10RegularFont(&ubuntu_10_regular);
EpdFont ui10BoldFont(&ubuntu_10_bold);
EpdFontFamily ui10FontFamily(10, &ui10RegularFont, &ui10BoldFont);

EpdFont ui12RegularFont(&ubuntu_12_regular);
EpdFont ui12BoldFont(&ubuntu_12_bold);
EpdFontFamily ui12FontFamily(12, &ui12RegularFont, &ui12BoldFont);

// Definitions for SilentRestart.h. RTC_NOINIT survives ESP.restart() but not power loss.
RTC_NOINIT_ATTR uint32_t silentRebootMagic;
RTC_NOINIT_ATTR uint32_t silentRebootTarget;
RTC_NOINIT_ATTR uint32_t silentRebootPayload;
constexpr uint32_t SILENT_REBOOT_MAGIC = 0xC1EAB007;
constexpr uint32_t SILENT_REBOOT_TARGET_HOME = 0;
constexpr uint32_t SILENT_REBOOT_TARGET_READER = 1;
constexpr uint32_t SILENT_REBOOT_TARGET_SETTINGS = 2;
constexpr uint32_t SILENT_REBOOT_TARGET_JOIN_NETWORK = 3;
constexpr uint32_t SILENT_REBOOT_TARGET_MAX = SILENT_REBOOT_TARGET_JOIN_NETWORK;
constexpr uint32_t SILENT_REBOOT_LIGHT_ON = 1U << 0;
constexpr uint32_t SILENT_REBOOT_SUPPRESS_POWER = 1U << 1;

// How the device is coming back to life, resolved once at boot. Both resume
// flows suppress the splash and leave the panel holding its pre-boot frame; a
// plain boot shows the splash. See setup() for the resolution.
enum class BootResume : uint8_t {
  Splash,          // cold boot, flash, panic, or plain reboot
  Silent,          // heap-defrag ESP.restart() (RTC flag; lost on power loss)
  SplashlessWake,  // wake from deep sleep with the splash suppressed by the SD flag
};

// Latched true once enterDeepSleep() commits to sleeping, before it tears down
// the current activity. WiFi activities call silentRestart() in onExit() to
// clear heap fragmentation on the way out, but deep sleep is a full chip reset
// on wake and already clears the heap, so rebooting here would just power the
// device back up against the user's sleep gesture. Never cleared:
// startDeepSleep() does not return, so a set latch only ends at the wakeup reset.
static bool deepSleepInProgress = false;

// A silent restart is internal maintenance, so the light must come back exactly
// as the user left it. SETTINGS.frontlightOn is the saved preference and
// legitimately diverges from the live state (a wake with Restore Light on Wake
// off leaves the light off while the saved "was on" preference is kept), so
// carry the live state across the reboot instead of re-deriving it from
// settings. Cleared with the magic in setup().
static void armSilentReboot(const uint32_t target) {
  silentRebootTarget = target;
  silentRebootPayload = Frontlight.isOn() ? SILENT_REBOOT_LIGHT_ON : 0;
  if (mappedInputManager.suppressPowerAfterRestart()) silentRebootPayload |= SILENT_REBOOT_SUPPRESS_POWER;
  silentRebootMagic = SILENT_REBOOT_MAGIC;
}

static void applySlideSwitchAtWake() {
  if (!gpio.hasToggleSwitch()) return;
  const bool on = gpio.isToggleSwitchOn();
  switch (SETTINGS.slideSwitchAction) {
    case CrossPointSettings::SLIDE_SWITCH_NIGHT_MODE:
      if ((SETTINGS.screenInverted != 0) == on) return;
      SETTINGS.screenInverted = on;
      break;
    case CrossPointSettings::SLIDE_SWITCH_TOUCH_CONTROLS:
      if ((SETTINGS.touchReaderControls != CrossPointSettings::TOUCH_READER_OFF) == on) return;
      SETTINGS.touchReaderControls = on ? CrossPointSettings::TOUCH_READER_ON : CrossPointSettings::TOUCH_READER_OFF;
      break;
    default:
      if (!Frontlight.present() || (Frontlight.isOn() == on && (SETTINGS.frontlightOn != 0) == on)) return;
      Frontlight.setOn(on);
      SETTINGS.frontlightOn = on;
      break;
  }
  SETTINGS.saveToFile();
}

// Returns instead of rebooting when sleep supersedes the reboot; callers keep
// running in that case.
static bool prepareSilentRestartTo(const uint32_t target, const char* targetName) {
  if (deepSleepInProgress) return false;  // sleeping supersedes the heap-defrag reboot
  armSilentReboot(target);
  LOG_DBG("MAIN", "Silent restart (target=%s)", targetName);
  return true;
}

bool prepareSilentRestartToReader() { return prepareSilentRestartTo(SILENT_REBOOT_TARGET_READER, "reader"); }

void finishSilentRestart() {
  delay(50);
  ESP.restart();
}

static void silentRestartTo(const uint32_t target, const char* targetName) {
  if (!prepareSilentRestartTo(target, targetName)) return;
  // E-ink retains the previous frame until the target's first paint lands
  // (~2-3s). Without an overlay, users don't see the reboot and fire input
  // through to the new activity. On Home, Select on the default
  // selectorIndex=0 opens the most-recent book, looking like a trampoline back
  // to the reader they just exited.
  GUI.drawPopup(renderer, tr(STR_LOADING_POPUP));
  finishSilentRestart();
}

void silentRestart() { silentRestartTo(SILENT_REBOOT_TARGET_HOME, "home"); }

void silentRestartToReader() { silentRestartTo(SILENT_REBOOT_TARGET_READER, "reader"); }

void silentRestartToSettings() { silentRestartTo(SILENT_REBOOT_TARGET_SETTINGS, "settings"); }

void silentRestartToJoinNetwork() {
  if (deepSleepInProgress) return;
#if FREEINK_CAP_TOUCH
  // A software reset would cycle touch/frontlight rails; those boards proceed
  // into Join Network without the fresh-heap reboot (return, don't stop WiFi —
  // this runs on the way *in*, unlike the exit-time silentRestart()).
  if (BoardConfig::hasTouch()) return;
#endif
  armSilentReboot(SILENT_REBOOT_TARGET_JOIN_NETWORK);
  LOG_DBG("MAIN", "Silent restart (target=join-network)");
  GUI.drawPopup(renderer, tr(STR_LOADING_POPUP));
  delay(50);
  ESP.restart();
}

void restartToHomeAfterStorageHandoff() {
  if (deepSleepInProgress) return;  // sleeping supersedes the storage handoff reboot
  armSilentReboot(SILENT_REBOOT_TARGET_HOME);
  LOG_DBG("MAIN", "Restart after storage handoff (target=home)");
  GUI.drawPopup(renderer, tr(STR_LOADING_POPUP));
  delay(50);
  handoffUsbOtgToSerialJtag();
  ESP.restart();
}

// BLE physical host callbacks: heap, file transfer, speed and logging. Rust drives the tick and
// screen admission; the native sleep path still calls beforeSleep.
namespace pageturner {
std::atomic<bool> holdsCpu{false};

bleturner::Heap heap() {
  const auto h = HalMemory::getInternalHeap();
  return {h.freeBytes, h.largestBlockBytes};
}

bool yieldForRadio() { return true; }        // the reader keeps no parser alive between pages
bool fileTransferActive() { return false; }  // file transfer is a screen of its own: the radio is off there

// Publish the shared CPU hold; Rust then applies the existing HAL clock policy.
void holdFullSpeed(const bool hold) { holdsCpu.store(hold); }

void log(const bool error, const char* format, va_list args) {
#ifdef ENABLE_SERIAL_LOG
  if (!error && LOG_LEVEL < 1) return;
  char line[160];
  vsnprintf(line, sizeof(line), format, args);
  logPrintf(error ? "ERR" : "INF", "BLE", "%s", line);
#else
  (void)error;
  (void)format;
  (void)args;
#endif
}

const bleturner::Host host{heap, yieldForRadio, fileTransferActive, holdFullSpeed, log, nullptr};
}  // namespace pageturner

#if !FREEINK_BAND_ONLY
static void saveSleepFrameBuffer() {
  HalFile file;
  if (!Storage.openFileForWrite("SLP", SLEEP_FRAME_FILE, file)) return;
  file.write(renderer.getFrameBuffer(), renderer.getBufferSize());
  file.close();
}

#endif

static bool loadSleepFrameBuffer() {
  HalFile file;
  if (!Storage.openFileForRead("SLP", SLEEP_FRAME_FILE, file)) return false;
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (display.getController() == HalDisplay::Controller::UC8253 || BoardConfig::usesUc8279dBandPath()) {
    // SD shares the panel clock. Read both planes' complete source before selecting the panel.
    auto pixels = makeUniqueNoThrow<uint8_t[]>(display.getBufferSize());
    bool read = pixels != nullptr;
    for (int y = 0; read && y < residentpanel::height(); y += DetachedRows::bandHeight) {
      const int count = std::min(DetachedRows::bandHeight, residentpanel::height() - y) * residentpanel::stride();
      read = file.read(pixels.get() + y * residentpanel::stride(), count) == count;
    }
    file.close();
    Storage.remove(SLEEP_FRAME_FILE);
    if (!read) return false;
    ResidentImageFrame frame(
        renderer,
        [](void* raw, const XpGlyphTarget& strip, uint8_t) {
          memcpy(strip.buffer, static_cast<const uint8_t*>(raw) + strip.originY * strip.stride, strip.bufferLen);
          return true;
        },
        pixels.get());
    if (!frame.install()) return false;
    display.cleanupGrayscaleBuffers(pixels.get());
    renderer.publishPresentation(nullptr);
    return true;
  }
#endif
#if FREEINK_DEVICE_X4 && CONFIG_IDF_TARGET_ESP32C3
#if !FREEINK_BAND_ONLY
  if (BoardConfig::usesX4BandPath())
#endif
  {
    // The C3 X4 retains the glass on wake and does not seed the controller RAM here.
    uint8_t chunk[128];
    size_t left = display.getBufferSize();
    while (left) {
      const auto count = std::min(left, sizeof(chunk));
      if (file.read(chunk, count) != count) break;
      left -= count;
    }
    file.close();
    Storage.remove(SLEEP_FRAME_FILE);
    return left == 0;
  }
#endif
#if !FREEINK_BAND_ONLY
  const size_t bufferSize = display.getBufferSize();
  const size_t bytesRead = file.read(display.getFrameBuffer(), bufferSize);
  file.close();
  if (bytesRead != bufferSize) {
    Storage.remove(SLEEP_FRAME_FILE);
    return false;
  }
  Storage.remove(SLEEP_FRAME_FILE);
  return true;
#elif !(FREEINK_DEVICE_X4 && CONFIG_IDF_TARGET_ESP32C3)
  return false;
#endif
}

// Keep just the best two distinct networks. A scan can include several APs per network.
struct SleepNetworks {
  std::optional<WifiCredential> first;
  std::optional<WifiCredential> second;
};

static SleepNetworks pickSleepNetworks() {
  if (xp_wifi_store_count() <= 1) return {wifi_store::getCredentialAt(0), {}};

  SleepNetworks picks;
  int32_t best = INT32_MIN;
  int32_t next = INT32_MIN;
  const auto last = wifi_store::getLastConnectedSsid();
  const int16_t found = WiFi.scanNetworks();
  for (int16_t i = 0; i < found; ++i) {
    auto credential = wifi_store::findCredential(WiFi.SSID(i).c_str());
    if (!credential) continue;
    const int32_t rank = credential->ssid == last ? INT32_MAX : WiFi.RSSI(i);
    if (picks.first && picks.first->ssid == credential->ssid) {
      best = std::max(best, rank);
    } else if (rank > best) {
      picks.second = std::move(picks.first);
      next = best;
      picks.first = std::move(credential);
      best = rank;
    } else if (rank > next) {
      picks.second = std::move(credential);
      next = rank;
    }
  }
  WiFi.scanDelete();
  return picks;
}

class SleepNetwork {
 public:
  explicit SleepNetwork(bool allowed) : allowed(allowed) {}
  bool join(bool showPopup);

 private:
  bool allowed;
  bool attempted = false;
};

[[gnu::noinline]] bool SleepNetwork::join(const bool showPopup) {
  if (!allowed) return false;
  if (WiFi.status() == WL_CONNECTED) return true;
  if (attempted) return false;
  attempted = true;
  // A failed reading is not a low battery: only a known low level skips the join.
  uint16_t battery = 0;
  if (!powerManager.readBatteryPercentage(battery)) {
    LOG_INF("SLP", "Battery level unreadable; joining WiFi anyway");
  } else if (battery < 20) {
    LOG_INF("SLP", "Sleep WiFi join skipped: battery %u%% is below 20%%", battery);
    return false;
  }
  // Sleep can be the first WiFi use since boot or deep-sleep wake.
  xp_wifi_store_load();
  if (showPopup) GUI.drawPopup(renderer, tr(STR_LOADING_POPUP));
  WiFi.mode(WIFI_STA);
  const auto networks = pickSleepNetworks();
  if (!networks.first) {
    LOG_INF("SLP", "Sleep WiFi join skipped: no saved network in range");
    return false;
  }
  // Start each attempt with a clean station and prefer the strongest access point.
  WiFi.persistent(false);
  WiFi.setScanMethod(WIFI_ALL_CHANNEL_SCAN);
  WiFi.setSortMethod(WIFI_CONNECT_AP_BY_SIGNAL);
  for (const auto* choice : {&networks.first, &networks.second}) {
    if (!*choice) break;
    const auto& network = **choice;
    WiFi.disconnect(true, true);
    delay(100);
    WiFi.begin(network.ssid.c_str(), network.password.c_str());
    const uint32_t started = millis();
    while (WiFi.status() != WL_CONNECTED && static_cast<uint32_t>(millis() - started) < 10000) {
      delay(100);
    }
    if (WiFi.status() == WL_CONNECTED) break;
    LOG_INF("SLP", "Join timed out (status %d)", static_cast<int>(WiFi.status()));
  }
  if (WiFi.status() != WL_CONNECTED) return false;
  // Modem sleep can stall requests for seconds; the radio is torn down right after this work.
  WiFi.setSleep(false);
  trustedtime::startSync();  // snap the clock floor while the network is up
  return true;
}

constexpr pluginevents::DrainLimits SLEEP_DRAIN_LIMITS{4, 15000};

// Deliver before painting so a plugin can replace the sleep image. DNS or TCP can outlast the budget.
[[gnu::noinline]] static void deliverSleepPluginEvents(SleepNetwork& network) {
  // Activity-owned state must be queued before sleep.enter and before this
  // same-sleep drain. The hook is idempotent with ordinary activity teardown.
  activityManager.prepareForSleep();

  // Sleeping straight out of a book is the common flow, but the reader's own
  // reader.exit only fires later, inside goToSleep() — after this drain. Carry
  // the book and progress on sleep.enter itself so a sync handler bound to it
  // pushes current progress on THIS connection, not the next one.
  const ScreenshotInfo info = activityManager.getScreenshotInfo();
  if (info.readerType != ScreenshotInfo::ReaderType::None && !APP_STATE.openEpubPath.empty()) {
    char percent[8], endPercent[8];
    snprintf(percent, sizeof(percent), "%d", info.progressPercent);
    snprintf(endPercent, sizeof(endPercent), "%d", info.endProgressPercent);
    const pluginevents::Var vars[] = {
        {"book", APP_STATE.openEpubPath.c_str()}, {"percent", percent}, {"end_percent", endPercent}};
    pluginevents::emit(pluginevents::Event::SleepEnter, vars, std::size(vars));
  } else {
    pluginevents::emit(pluginevents::Event::SleepEnter, nullptr, 0);
  }
  if (WiFi.status() != WL_CONNECTED && !pluginevents::wantsConnectAny()) return;
  if (network.join(true)) pluginevents::drain(&renderer, 4, SLEEP_DRAIN_LIMITS);
}

// The reader has closed and the sleep image is already on the panel.
[[gnu::noinline]] static void syncBookOnSleep(SleepNetwork& network) {
  if (!syncEngine::sleepSyncPending()) return;
#if FREEINK_DEVICE_PICCO
  if (gpio.isUsbConnected()) {
    syncEngine::cancelSleepSync();
    return;
  }
#endif
  if (!network.join(false)) {
    syncEngine::cancelSleepSync();
    return;
  }
  {
    RenderLock lock;
#if !CONFIG_IDF_TARGET_ESP32C3 && !FREEINK_BAND_ONLY
    GfxRenderer::FrameBufferLoan loan(renderer);
#endif
    if (!syncEngine::prepareSleepSync()) return;
  }
#if CONFIG_IDF_TARGET_ESP32C3
  RenderLock lock;
#endif
  syncEngine::syncOnSleep();
}

#if FREEINK_DEVICE_PICCO
// Charge strip along the bottom of the retained sleep screen.
static void drawSleepChargeStrip(const bool charging, const uint16_t percent) {
  RenderLock lock;
  const int h = renderer.getLineHeight(SMALL_FONT_ID) + 12;
  const int y = renderer.getScreenHeight() - h;
  renderer.fillRect(0, y, renderer.getScreenWidth(), h, false);
  char text[48];
  snprintf(text, sizeof(text), "%s  %u%%", charging ? tr(STR_CHARGING) : tr(STR_CHARGED), percent);
  renderer.drawCenteredText(SMALL_FONT_ID, y + 6, text);
  if (!renderer.displayRetainedGrayscaleOverlay(0, y, renderer.getScreenWidth(), h)) {
    renderer.displayBuffer(HalDisplay::FAST_REFRESH);
  }
}

// Shows the charge strip while the power HAL holds sleep on USB power, and
// removes it again if USB goes away. Returns true when the power button ended
// the hold.
static bool holdSleepWhileUsbPowered() {
  if (!gpio.isUsbConnected()) return false;
  // Keep the sleep frame so unplugging can remove the strip. 48 KB of PSRAM,
  // freed when the hold ends.
  const size_t frameSize = renderer.getBufferSize();
  auto* const sleepFrame = static_cast<uint8_t*>(heap_caps_malloc(frameSize, MALLOC_CAP_SPIRAM));
  if (sleepFrame) memcpy(sleepFrame, renderer.getFrameBuffer(), frameSize);
  const bool buttonPressed = powerManager.holdWhileUsbPowered(gpio, drawSleepChargeStrip);
  if (!buttonPressed) {
    RenderLock lock;
    if (sleepFrame) memcpy(renderer.getFrameBuffer(), sleepFrame, frameSize);
    const int h = renderer.getLineHeight(SMALL_FONT_ID) + 12;
    const int y = renderer.getScreenHeight() - h;
    if (!renderer.displayRetainedGrayscaleOverlay(0, y, renderer.getScreenWidth(), h, true) && sleepFrame) {
      renderer.displayBuffer(HalDisplay::FAST_REFRESH);
    }
  }
  heap_caps_free(sleepFrame);
  return buttonPressed;
}
#endif

struct SleepEntry {
  HalPowerManager::Lock powerLock;
  SleepNetwork network{false};
  bool quickResume;
};
static_assert(sizeof(SleepEntry) <= sizeof(uintptr_t) && alignof(SleepEntry) <= alignof(uintptr_t));

void enterDeepSleep(bool fromTimeout, uintptr_t* storage, bool afterSave) {
  if (!afterSave) {
    auto& entry = *::new (storage) SleepEntry;
    APP_STATE.lastSleepFromReader = activityManager.isReaderActivity();

    // Sleep may end in a power-off (battery death, latch); persist the clock
    // floor now so a later cold boot resumes from it.
    trustedtime::note();

    // Stop Bluetooth before plugin delivery can start WiFi; a timeout defers delivery.
    deepSleepInProgress = true;
    const bool bluetoothStopped = bleturner::beforeSleep(2000);
    if (!bluetoothStopped) LOG_ERR("SLP", "Bluetooth did not stop; deferring sleep-event delivery");
    beginReaderSleepPage();
    auto& network = entry.network;
    network = SleepNetwork(bluetoothStopped);
    deliverSleepPluginEvents(network);

    entry.quickResume = SETTINGS.sleepScreen == CrossPointSettings::SLEEP_SCREEN_MODE::QUICK_RESUME ||
                        (fromTimeout && SETTINGS.quickResumeSleepScreen ==
                                            CrossPointSettings::QUICK_RESUME_SLEEP_SCREEN::QUICK_RESUME_AFTER_TIMEOUT);
    // Every sleep mode leaves a complete retained frame on the e-ink panel. Keep
    // it visible until the first useful reader or home paint replaces it.
    APP_STATE.showBootScreen = false;

    return;
  }

  auto& entry = *std::launder(reinterpret_cast<SleepEntry*>(storage));
  auto& network = entry.network;
  activityManager.goToSleep(fromTimeout);
  endReaderSleepPage();

  if (entry.quickResume) {
#if !FREEINK_BAND_ONLY
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
    if (!display.usesBandPath())
#endif
      saveSleepFrameBuffer();
#endif
  } else if (Storage.exists(SLEEP_FRAME_FILE)) {
    // A stale Quick Resume frame must not replace the selected sleep screen during wake.
    Storage.remove(SLEEP_FRAME_FILE);
  }

  syncBookOnSleep(network);

  // Tear down WiFi so the modem power domain isn't held alive across deep sleep.
  // Wake from deep sleep is effectively a chip reset, so no state needs to survive.
  if (WiFi.getMode() != WIFI_MODE_NULL) {
    WiFi.disconnect(true);
    WiFi.mode(WIFI_OFF);
  }

#if FREEINK_DEVICE_PICCO
  const bool wakeOnHeldButton = holdSleepWhileUsbPowered();
#else
  const bool wakeOnHeldButton = false;
#endif

  halTiltSensor.deepSleep();
  display.deepSleep();
  Storage.prepareForDeepSleep();
  LOG_DBG("MAIN", "Entering deep sleep");
  drainLogs();

  powerManager.startDeepSleep(gpio, wakeOnHeldButton);
  std::destroy_at(&entry);
}

namespace {
void mappedSnapshot(uint8_t physical, uint8_t fullButtons, uint8_t consumeRelease, uint8_t homeAction,
                    XpAppMappedSnapshot* snapshot) {
  const auto home = static_cast<HomeButtonAction>(homeAction);
  *snapshot = {};
  auto& input = snapshot->input;
  if (fullButtons) {
    constexpr MappedInputManager::Button buttons[] = {
        MappedInputManager::Button::Back,        MappedInputManager::Button::Confirm,
        MappedInputManager::Button::NavNext,     MappedInputManager::Button::NavPrevious,
        MappedInputManager::Button::Left,        MappedInputManager::Button::Right,
        MappedInputManager::Button::Up,          MappedInputManager::Button::Down,
        MappedInputManager::Button::Power,       MappedInputManager::Button::PageBack,
        MappedInputManager::Button::PageForward, MappedInputManager::Button::ScreenLeft,
        MappedInputManager::Button::ScreenRight, MappedInputManager::Button::ScreenUp,
        MappedInputManager::Button::ScreenDown};
    for (unsigned i = 0; i < sizeof(buttons) / sizeof(buttons[0]); ++i) {
      if (mappedInputManager.wasPressed(buttons[i], home)) input.pressed |= 1u << i;
      if (mappedInputManager.wasReleased(buttons[i], home)) input.released |= 1u << i;
      if (mappedInputManager.isPressed(buttons[i])) input.held |= 1u << i;
    }
    input.now_ms = millis();
    input.held_ms = mappedInputManager.getHeldTime(home);
    const auto touch = touchSnapshotFrom(mappedInputManager);
    input.touch_x = touch.touchX;
    input.touch_y = touch.touchY;
    input.touch_flags = (touch.touchPressed ? XP_UI_TOUCH_PRESSED : 0) |
                        (touch.touchReleased ? XP_UI_TOUCH_RELEASED : 0) | (touch.touchHeld ? XP_UI_TOUCH_HELD : 0);
  }
  const bool homeKeys = !physical && !consumeRelease;
  if (fullButtons || homeKeys) {
    switch (mappedInputManager.wasSwipe()) {
      case MappedInputManager::SwipeDir::Up:
        input.swipe = XP_UI_SWIPE_UP;
        break;
      case MappedInputManager::SwipeDir::Down:
        input.swipe = XP_UI_SWIPE_DOWN;
        break;
      case MappedInputManager::SwipeDir::Left:
        input.swipe = XP_UI_SWIPE_LEFT;
        break;
      case MappedInputManager::SwipeDir::Right:
        input.swipe = XP_UI_SWIPE_RIGHT;
        break;
      case MappedInputManager::SwipeDir::None:
        break;
    }
  }
  if (homeKeys) {
    input.now_ms = millis();
    snapshot->home_key_pressed = gpio.wasHomeKeyPressed();
    snapshot->home_key_tapped = gpio.wasHomeKeyTapped();
    snapshot->home_key_long_pressed = gpio.wasHomeKeyLongPressed();
    snapshot->has_home_key = gpio.hasHomeKey();
  }
  if (physical || homeKeys) {
    snapshot->power_released = gpio.wasReleased(HalGPIO::BTN_POWER);
    snapshot->power_held = gpio.isPressed(HalGPIO::BTN_POWER);
    snapshot->physical_down = gpio.isPressed(HalGPIO::BTN_DOWN);
    if (snapshot->power_held || snapshot->power_released) snapshot->power_held_ms = gpio.getPowerButtonHeldTime();
  }
  if (homeKeys) {
    snapshot->power_physical = mappedInputManager.isPowerHeld();
    snapshot->shared_confirm_release =
        !CrossPointSettings::hasPowerDoubleClick() && gpio.wasReleased(HalGPIO::BTN_CONFIRM);
  }
  if (physical) {
    if (!fullButtons && mappedInputManager.wasReleased(MappedInputManager::Button::Power, home))
      input.released |= XP_UI_POWER;
    snapshot->any_pressed = gpio.wasAnyPressed();
    snapshot->any_released = gpio.wasAnyReleased();
    snapshot->touch_activity = gpio.wasTouchActivity();
    snapshot->has_switch = gpio.hasToggleSwitch();
    snapshot->switch_on = gpio.isToggleSwitchOn();
    snapshot->usb_changed = gpio.wasUsbStateChanged();
  }
  if (consumeRelease) {
    snapshot->suppressed_release = mappedInputManager.consumeSuppressedRelease();
    snapshot->home_gesture = mappedInputManager.wasHomeGesture(home);
    snapshot->light_panel_gesture = mappedInputManager.wasLightPanelGesture();
    int tx = 0, ty = 0;
    snapshot->status_bar_tap = mappedInputManager.hasTouch() && mappedInputManager.wasScreenTapped(tx, ty) && ty < 44 &&
                               !HeaderBackTapTarget::contains(tx, ty);
  }
  snapshot->cpu_hold = pageturner::holdsCpu.load();
}

uint8_t serviceConsole(uint8_t pending) {
  if (!pending) {
    if (logSerial.available() <= 0) return 0;
    String line = logSerial.readStringUntil('\n');
    if (!line.startsWith("CMD:")) return 0;
    String command = line.substring(4);
    command.trim();
    if (command != "SCREENSHOT") return 0;
  }
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (display.usesBandPath()) {
    // Redrawing the source after the idle drop to 10 MHz takes over ten seconds. Take the
    // power lock under the render lock: the render task holds both locks together.
    std::optional<HalPowerManager::Lock> powerLock;
    return static_cast<uint8_t>(writeSerialScreenshot<RenderLock>(
        display, logSerial,
        [&powerLock](DetachedRows& rows) {
          powerLock.emplace();
          auto* source = renderer.displayedSource();
          return source && source->captureDetachedRows(rows);
        },
        [] { LOG_INF("FBF", "Serial screenshot source ready"); }, static_cast<SerialScreenshotState>(pending)));
  }
#endif
  // Buffered controllers expose the live pixels, including concurrent draws.
  if (const auto* pixels = display.getFrameBuffer()) {
    const auto size = display.getBufferSize();
    writeScreenshotHeader(display, logSerial, size);
    writeScreenshotTrailer(logSerial, writeScreenshotChunks(logSerial, pixels, size, 0));
  } else {
    logSerial.printf("SCREENSHOT_ERROR:source unavailable\n");
  }
  return 0;
}

const XpAppRuntime& appRuntime() {
  static const XpAppRuntime runtime{
      .input_mapped_query = mappedSnapshot,
      .input_poll = [](uint8_t phase, uint8_t sharedPower) -> XpHalInputPoll {
        switch (static_cast<XpAppInputPhase>(phase)) {
          case XP_APP_INPUT_POLL:
            gpio.setSharedConfirmPowerShortPressEmitsPower(sharedPower != 0);
            return mappedInputManager.pollRaw();
          case XP_APP_INPUT_FEEDBACK:
            mappedInputManager.pollFeedback();
            break;
          case XP_APP_INPUT_FINISH:
            mappedInputManager.pollFinish();
            break;
        }
        return {};
      },
      .input_power_suppressed = [](uint8_t suppressed) { mappedInputManager.setPowerSuppressed(suppressed != 0); },
      .input_remote_click = [](uint8_t button) -> uint8_t {
        return mappedInputManager.injectRemoteClick(static_cast<RemoteButton>(button));
      },
      .loop_settings =
          [](XpAppSettings* settings) {
            *settings = {};
            const auto& stored = SETTINGS;
            settings->power_duration = stored.getPowerButtonDuration();
            settings->sleep_minutes = stored.sleepTimeoutMinutes;
            settings->idle_power_saving = HalPowerManager::IDLE_POWER_SAVING_MS;
            settings->home_tap = stored.homeButtonTapAction;
            settings->home_double = stored.homeButtonDoubleTapAction;
            settings->home_long = stored.homeButtonLongPressAction;
            settings->short_power = stored.shortPwrBtn;
            settings->double_power = stored.doublePwrBtn;
            settings->slide_action = stored.slideSwitchAction;
            settings->tilt = stored.tiltPageTurn;
            settings->reader_orientation = stored.orientation;
            settings->fading_fix = CrossPointSettings::fadingFixSupported() && stored.fadingFix;
            settings->screen_inverted = stored.screenInverted;
            settings->touch_reader = stored.touchReaderControls;
            settings->frontlight_on = stored.frontlightOn;
            settings->can_double_power = CrossPointSettings::hasPowerDoubleClick();
            settings->is_papermono = FREEINK_DEVICE_PAPERMONO;
          },
      .display_geometry = []() -> XpAppDisplayGeometry {
        return {renderer.getScreenWidth(), renderer.getScreenHeight(), renderer.getOrientation(),
                static_cast<uint8_t>(renderer.hasFrameBuffer()),
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
                static_cast<uint8_t>(display.usesBandPath())
#else
                0
#endif
        };
      },
      .header_back_clear = [] { HeaderBackTapTarget::clear(); },
      .now_ms = []() -> uint32_t { return millis(); },
      .delay_ms = [](uint32_t ms) { delay(ms); },
      .raw_input_sample = [](XpHalRawInput* out) { *out = gpio.rawInputSample(); },
      .yield_task = [] { yield(); },
      .power_context = [](XpHalPowerContext* out) { *out = powerManager.context(); },
      .tilt_context = [](XpHalTiltContext* out) { *out = halTiltSensor.context(); },
      .battery_capacity_step = []() -> uint8_t { return BatteryMonitor::loadDesignCapacity(); },
      .display_poll =
          [](uint8_t fadingFix, uint8_t idleDue) {
            renderer.setFadingFix(fadingFix);
            if (!idleDue && !BoardConfig::isEegoA4()) return;
            RenderLock lock(RenderLock::Mode::Try);
            if (lock.ownsLock()) display.controllerIdle();
          },
      .memory_diagnostic =
          [] {
            if (!(Serial || FREEINK_LOG_TRANSPORT == FREEINK_LOG_TRANSPORT_ROM_PRINTF)) return;
            [[maybe_unused]] const auto heap = HalMemory::getInternalHeap();
            LOG_INF("MEM", "Free: %zu bytes, Total: %zu bytes, Min Free: %zu bytes, MaxAlloc: %zu bytes",
                    heap.freeBytes, heap.totalBytes, heap.minFreeBytes, heap.largestBlockBytes);
#ifdef BOARD_HAS_PSRAM
            [[maybe_unused]] const auto psram = HalMemory::getPsramHeap();
            LOG_INF("MEM", "PSRAM: Free: %zu bytes, Total: %zu bytes, Min Free: %zu bytes, MaxAlloc: %zu bytes",
                    psram.freeBytes, psram.totalBytes, psram.minFreeBytes, psram.largestBlockBytes);
#endif
          },
      .console_service = serviceConsole,
      .screenshot = [](const XpAppScreenshot* info) { ScreenshotUtil::takeScreenshot(renderer, *info); },
      .touch_feedback = [](uint8_t longPress) { haptic_feedback::touchAction(longPress != 0); },
      .frontlight_present = []() -> uint8_t { return Frontlight.present(); },
      .light_state = []() { return Frontlight.lightState(); },
      .light_output = [](uint8_t brightness) { Frontlight.writeOutput(brightness); },
      .settings_save =
          [](const XpAppSettings* settings) {
            SETTINGS.frontlightOn = settings->frontlight_on;
            SETTINGS.screenInverted = settings->screen_inverted;
            SETTINGS.touchReaderControls = settings->touch_reader;
          },
      .wifi_active = []() -> uint8_t { return WiFi.getMode() != WIFI_MODE_NULL; },
      .ble_restart = [](uint8_t phase, uint8_t lightOn) -> uint8_t {
        switch (static_cast<XpAppBleRestartPhase>(phase)) {
          case XP_APP_BLE_RESTART_ALLOWED:
            return !deepSleepInProgress;
          case XP_APP_BLE_RESTART_ARM:
            silentRebootTarget = SILENT_REBOOT_TARGET_READER;
            silentRebootPayload = lightOn ? SILENT_REBOOT_LIGHT_ON : 0;
            if (mappedInputManager.suppressPowerAfterRestart()) silentRebootPayload |= SILENT_REBOOT_SUPPRESS_POWER;
            silentRebootMagic = SILENT_REBOOT_MAGIC;
            LOG_DBG("MAIN", "Silent restart (target=reader)");
            return 1;
          case XP_APP_BLE_RESTART_EXECUTE:
            ESP.restart();
            return 1;
        }
        return 0;
      },
      .sleep_enter = enterDeepSleep,
      .diagnostic =
          [](uint8_t event, uint32_t first, uint32_t second) {
            switch (event) {
              case 0:
                LOG_DBG("ACT", "Entering activity: Home");
                break;
              case 1:
                LOG_DBG("ACT", "Exiting activity: Home");
                break;
              case 2:
                LOG_ERR("ACT", "OOM: Rust application resource %u", first);
                break;
              case 3:
                LOG_ERR("RUI", "Cannot build or paint Home scene");
                break;
              case 5:
                LOG_DBG("LOOP", "New max loop duration: %lu ms (activity: %lu ms)", static_cast<unsigned long>(first),
                        static_cast<unsigned long>(second));
                break;
              case 6:
                LOG_DBG("SLP", "Auto-sleep triggered after %lu ms of inactivity", static_cast<unsigned long>(first));
                break;
              case 7:
                LOG_DBG("MAIN", "Power button held %lums, sleeping", static_cast<unsigned long>(first));
                break;
              case 8:
                LOG_DBG("MAIN", "Manual screen refresh triggered");
                break;
              case 9:
                LOG_ERR("ACT", "Pop set but currentActivity is null; ignoring pop request");
                break;
              case 10:
                LOG_ERR("ACT", "Result transfer failed for kind=%u", first);
                break;
              case 11:
                LOG_INF("LIGHT", "Frontlight toggled %s", first ? "on" : "off");
                break;
              case 12:
                LOG_INF("SWITCH", "Slide switch %s", first ? "on" : "off");
                break;
              default:
                break;
            }
          },
  };
  return runtime;
}
}  // namespace

void setupDisplayAndFonts(bool seamless = false) {
#if !FREEINK_MCU_C3
  // C3 resolves its controller in HalGPIO::begin() before SPI claims the
  // display pins. X4 Pro skips that C3-only path, so probe here before
  // display.begin() selects and initializes its panel driver.
  static bool controllerResolved = false;
  if (!controllerResolved) {
    controllerResolved = true;
    if (freeink::applyXteinkDisplayController()) {
      LOG_DBG("MAIN", "Panel controller: UltraChip UC81xx variant detected");
    }
  }
#endif

  display.begin(seamless);
  {
    uint8_t levels[4];
    display.imageGrayLevels(levels);
    setPanelGrayLevels(levels);
  }
  renderer.begin();
  activityManager.begin(appRuntime());
  LOG_DBG("MAIN", "Display initialized");

  renderer.setFontCacheManager(&fontCacheManager);
  renderer.insertFont(NOTOSANS_14_FONT_ID, notosans14FontFamily);
#ifndef OMIT_FONTS
  renderer.insertFont(NOTOSANS_12_FONT_ID, notosans12FontFamily);
  renderer.insertFont(NOTOSANS_16_FONT_ID, notosans16FontFamily);
  renderer.insertFont(NOTOSANS_18_FONT_ID, notosans18FontFamily);
#endif  // OMIT_FONTS
  renderer.insertFont(UI_10_FONT_ID, ui10FontFamily);
  renderer.insertFont(UI_12_FONT_ID, ui12FontFamily);
  renderer.insertFont(SMALL_FONT_ID, smallFontFamily);

  // Discover and load SD card fonts
  sdFontSystem.begin(renderer);
  sdFontSystem.applyUiFont(renderer, SETTINGS.uiFontFamilyName);

  LOG_DBG("MAIN", "Fonts setup");
}

void setup() {
  registerLogLoopTask();
  BoardConfig::holdPowerRails();

#ifdef ENABLE_SERIAL_LOG
#ifdef CROSSPOINT_WAIT_FOR_USB_SERIAL
  // Development builds preserve reliable early CDC logs; release builds let
  // enumeration proceed asynchronously so users do not pay this startup cost.
  delay(250);
#endif
  Serial.begin(115200);
#if LOG_SERIAL_HAS_TX_TIMEOUT
  logSerial.setTxTimeoutMs(1);  // This is a load-bearing 1. Do not modify.
#endif
#endif

  HalSystem::begin();
  constexpr char RUST_CHECK[] = "123456789";
  const auto* rustCheck = reinterpret_cast<const uint8_t*>(RUST_CHECK);
  [[maybe_unused]] const bool rustOk =
      xp_fnv1a64(rustCheck, sizeof(RUST_CHECK) - 1) == ZipFile::fnvHash64(RUST_CHECK, sizeof(RUST_CHECK) - 1) &&
      xp_crc32(rustCheck, sizeof(RUST_CHECK) - 1) == mz_crc32(0, rustCheck, sizeof(RUST_CHECK) - 1);
  LOG_INF("RUST", "ABI version %lu; self-check %s", static_cast<unsigned long>(xp_abi_version()),
          rustOk ? "OK" : "MISMATCH");
  // checkPanic() clears the watchdog capture marker after a successful SD
  // dump, so retain the boot classification for the later activity route.
  const bool rebootedFromPanic = HalSystem::isRebootFromPanic();

  // Read-and-clear so a panic later in setup() doesn't loop into silent reboot.
  // Bound the target range too — RTC_NOINIT memory is uninitialized on cold boot.
  const bool isSilentReboot = (silentRebootMagic == SILENT_REBOOT_MAGIC);
  const uint32_t snapshotTarget =
      (isSilentReboot && silentRebootTarget <= SILENT_REBOOT_TARGET_MAX) ? silentRebootTarget : 0;
  const bool suppressRestartPower = isSilentReboot && (silentRebootPayload & SILENT_REBOOT_SUPPRESS_POWER) != 0;
  const bool silentRebootLightOn = isSilentReboot && (silentRebootPayload & SILENT_REBOOT_LIGHT_ON) != 0;
  silentRebootMagic = 0;
  silentRebootTarget = 0;
  silentRebootPayload = 0;

  gpio.begin();
  powerManager.begin();

  // Board TX-power ceiling. It can only be set once WiFi has started, so it is
  // applied on every STA/AP start rather than at each place that brings WiFi up.
  if (BoardConfig::ACTIVE.wifiMaxTxPower != 0) {
    const auto applyTxCap = [](arduino_event_id_t, arduino_event_info_t) {
      const esp_err_t err = esp_wifi_set_max_tx_power(static_cast<int8_t>(BoardConfig::ACTIVE.wifiMaxTxPower));
      if (err != ESP_OK) LOG_ERR("WIFI", "TX power cap failed: %d", err);
    };
    WiFi.onEvent(applyTxCap, ARDUINO_EVENT_WIFI_STA_START);
    WiFi.onEvent(applyTxCap, ARDUINO_EVENT_WIFI_AP_START);
  }

  const auto wakeupReason = gpio.getWakeupReason();
  // Sample the wake hold now — a click wake is released within milliseconds of
  // boot — but defer the sleep-or-boot decision until SETTINGS is loaded below:
  // click-to-wake is a setting, and an X4 battery power-off cuts all power, so
  // only SD state survives to the next boot.
  constexpr unsigned long WAKE_HOLD_MS = PowerButtonInput::LONG_PRESS_MS;
  const bool wakeHoldVerified =
      wakeupReason != HalGPIO::WakeupReason::PowerButton || gpio.verifyPowerButtonWakeup(WAKE_HOLD_MS);

  // X4 Pro and X4 Classic both map BTN_UP to GPIO0 — an ESP32-S3 boot strap — so
  // gate recovery on the non-strap Down key (GPIO7) to avoid a stuck-in-recovery loop.
  const auto recoveryButton = (BoardConfig::isX4Pro() || BoardConfig::isX4Classic()) ? MappedInputManager::Button::Down
                                                                                     : MappedInputManager::Button::Up;
  // The Picco has no second app slot to flash into (partitions_picco.csv).
  const bool recoveryFirmwareMode = wakeupReason == HalGPIO::WakeupReason::PowerButton && !BoardConfig::isPaperMono() &&
                                    !BoardConfig::isPicco() && mappedInputManager.isPressed(recoveryButton);

  halTiltSensor.begin();
  halClock.begin();

#if FREEINK_DEVICE_X4 || FREEINK_DEVICE_X3
  LOG_INF("MAIN", "Hardware detect: %s", gpio.deviceIsX3() ? "X3" : "X4");
#else
  LOG_INF("MAIN", "Device: %s", BoardConfig::ACTIVE.name);
#endif

  // SD Card Initialization
  // We need 6 open files concurrently when parsing a new chapter
  if (!Storage.begin()) {
    LOG_ERR("MAIN", "SD card initialization failed");
    setupDisplayAndFonts(isSilentReboot);
    activityManager.goToFullScreenMessage("SD card error", EpdFontFamily::BOLD);
    return;
  }

  HalSystem::checkPanic();

  APP_STATE.loadFromFile();
  const bool isSleepWake = wakeupReason == HalGPIO::WakeupReason::PowerButton;
  const bool isPersistedSleepWake = isSleepWake && !APP_STATE.showBootScreen;

  if (recoveryFirmwareMode) {
    LOG_INF("MAIN", "Recovery firmware mode (%s + POWER held at boot)",
            (BoardConfig::isX4Pro() || BoardConfig::isX4Classic()) ? "DOWN" : "UP");
  }

  // Touch boards default the reader menu to the toolbar overlay instead of the
  // full-screen list. Seeded before the load: fromJson() falls back to the
  // in-memory value only when the file carries no readerMenuStyle key, so a
  // user's saved choice (either style) still wins.
  if (gpio.hasTouch()) {
    SETTINGS.readerMenuStyle = CrossPointSettings::READER_MENU_TOOLBAR;
  }
  SETTINGS.loadFromFile();
  // Push the saved timezone's POSIX rule into the clock (migrating the legacy
  // UTC-offset setting on first boot after the update).
  timezones::applyToClock();
  xp_recent_load();
  I18N.setLanguage(static_cast<Language>(SETTINGS.language));
  KOREADER_STORE.loadFromFile();
  OPDS_STORE.loadFromFile();
  OPDS_TOKENS.loadFromFile();
  LCP_PASSPHRASES.loadFromFile();
  UITheme::getInstance().reload();
  ButtonNavigator::setMappedInputManager(mappedInputManager);
  pluginevents::refreshSubscriptions();
  // Seed the system clock from the battery-backed RTC: on RTC boards it is the
  // only real clock across power-off, and time() is what plugin event
  // timestamps, TLS and file dates read. Placed before trustedtime::init(),
  // whose floor restore vetoes a lagging RTC and restores the floor instead.
  struct tm rtcLocal;
  if (halClock.localTime(rtcLocal)) {
    // localTime() renders the RTC's UTC epoch under the TZ rule applied above,
    // so mktime() inverts it exactly (tm_isdst included).
    trustedtime::adopt(static_cast<int64_t>(mktime(&rtcLocal)));
    LOG_INF("CLK", "RTC clock read: %04d-%02d-%02d %02d:%02d", rtcLocal.tm_year + 1900, rtcLocal.tm_mon + 1,
            rtcLocal.tm_mday, rtcLocal.tm_hour, rtcLocal.tm_min);
  }
  // Restore the monotonic clock floor before anything reads time() (event
  // timestamps, loan-expiry checks).
  trustedtime::init();
  bleturner::begin(pageturner::host, SETTINGS.ble);

  switch (wakeupReason) {
    case HalGPIO::WakeupReason::PowerButton:
      // With Short Power Button Press = Sleep, a single click wakes on any
      // device; otherwise the button must remain held for a long press.
      // Picco: plugging in USB pulses the wake line; power on, as stock does.
      if (!wakeHoldVerified && SETTINGS.shortPwrBtn != CrossPointSettings::SHORT_PWRBTN::SLEEP &&
          !(FREEINK_DEVICE_PICCO && gpio.isUsbConnected())) {
        LOG_DBG("MAIN", "Power-button wake not held for %lu ms, sleeping", WAKE_HOLD_MS);
        Storage.prepareForDeepSleep();
        powerManager.startDeepSleep(gpio);
      }
      break;
    case HalGPIO::WakeupReason::AfterUSBPower:
      // Most devices return to sleep after a USB-powered cold boot.
      LOG_DBG("MAIN", "Wakeup reason: After USB Power");
#if FREEINK_DEVICE_X4PRO || FREEINK_DEVICE_X4CLASSIC || FREEINK_DEVICE_PAPERMONO || FREEINK_DEVICE_EEGO_A4 || \
    FREEINK_DEVICE_METALIO_EINK4 || FREEINK_DEVICE_PICCO || FREEINK_DEVICE_WS397
      // X4 Pro must stay awake so USB Serial/JTAG remains available after leaving
      // USB Drive and reconnecting the cable. Paper Mono has no armable GPIO wake
      // (its button is behind the PMIC). Metalio also needs native USB available
      // after a USB-powered boot, as does the Picco. EEGO A4's post-flash reset reads as
      // POWERON (native-USB), so a flash would otherwise be misclassified as a
      // USB-power cold boot and sleep. The Waveshare 3.97 reads the same way (its
      // USB detect is a PMIC register, and charge termination reads as "no USB").
      // Sleeping any of these here would strand the device in a USB-replug boot
      // loop (or sleep right after a flash).
      break;
#else
      Storage.prepareForDeepSleep();
      powerManager.startDeepSleep(gpio);
      break;
#endif
    case HalGPIO::WakeupReason::AfterFlash:
      // After flashing, just proceed to boot
    case HalGPIO::WakeupReason::Other:
    default:
      break;
  }

  // Restore the light only after accepting the wake, so rejected wakes stay dark.
  // Brightness and warmth are always restored. A normal wake starts with the
  // light off unless Restore Light on Wake is enabled; silent maintenance
  // reboots replay the live state captured at restart, so they neither go dark
  // nor light up against the user's wake preference. A slide switch bound to
  // the light decides it from its position instead.
  const bool restoreLightOn = isSilentReboot ? silentRebootLightOn
                              : slideSwitchOwnsLight()
                                  ? gpio.isToggleSwitchOn()
                                  : (SETTINGS.frontlightOn != 0 && SETTINGS.frontlightRestoreOnWake != 0);
  Frontlight.begin(SETTINGS.frontlightBrightness, SETTINGS.frontlightWarmth, restoreLightOn);
  // No light to toggle: drop the action so single clicks do not wait for a double click.
  if (!Frontlight.present() && SETTINGS.doublePwrBtn == CrossPointSettings::PWR_FRONTLIGHT) {
    SETTINGS.doublePwrBtn = CrossPointSettings::IGNORE;
  }

  LOG_DBG("MAIN", "Starting " CRUST_PRODUCT_NAME " version %s", CROSSPOINT_VERSION);
  applySlideSwitchAtWake();

  // Resolve the single boot-presentation decision. Skipping the splash also
  // skips the panel-clearing pass and the X3 initial-full-sync arming (see
  // HalDisplay::begin), so the first paint is FAST_REFRESH (~500ms) over the
  // retained frame and input dispatches against a visible UI.
  // Only a verified deep-sleep wake may use the one-shot persisted flag.
  // Otherwise a stale flag could suppress the splash on a cold boot.
  const BootResume resume = isSilentReboot         ? BootResume::Silent
                            : isPersistedSleepWake ? BootResume::SplashlessWake
                                                   : BootResume::Splash;
  bool allowFastInitialReaderRefresh = false;
  bool cleanInitialHome = false;

  setupDisplayAndFonts(resume != BootResume::Splash);

  switch (resume) {
    case BootResume::Silent:
      // Splash skipped: the routing block below picks the target activity; the
      // panel keeps showing the pre-reboot popup until that first paint lands.
      break;
    case BootResume::SplashlessWake:
      // One-shot flag: re-arm the splash for the next ordinary boot. Save
      // before any painting so a hang in the blocking paint path can't strand
      // us in a splashless-with-no-frame loop on the next boot.
      APP_STATE.showBootScreen = true;
      APP_STATE.saveToFile();
      cleanInitialHome = !Storage.exists(SLEEP_FRAME_FILE) || !loadSleepFrameBuffer();
#if !FREEINK_BAND_ONLY || (FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3)
      if (!cleanInitialHome && gpio.deviceIsX3()) {
        // begin() clears the X3 controller RAM, so restore the saved frame as
        // the baseline for the first reader paint without refreshing the panel.
#if !FREEINK_BAND_ONLY
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
        if (!display.usesBandPath())
#endif
          renderer.cleanupGrayscaleWithFrameBuffer();
#endif
        allowFastInitialReaderRefresh = true;
      }
#endif
      break;
    case BootResume::Splash:
      activityManager.goToBoot();
#if FREEINK_DEVICE_EEGO_A4
      cleanInitialHome = BoardConfig::isEegoA4();
#endif
      break;
  }

  // Output polarity is resolved per render by ActivityManager (night mode
  // inverts only the reading surfaces), so nothing to restore here.

  const bool isSharedBackPower = BoardConfig::ACTIVE.input.back == BoardConfig::ACTIVE.input.power &&
                                 BoardConfig::ACTIVE.input.back != BoardConfig::PIN_UNASSIGNED;
  if (recoveryFirmwareMode) {
    // Skip normal home/reader routing: jump straight into the SD firmware picker.
    activityManager.replaceActivity(
        std::make_unique<SdFirmwareUpdateActivity>(renderer, mappedInputManager, /*recoveryMode=*/true));
  } else if (rebootedFromPanic) {
    // If we rebooted from a panic, go to crash report screen to show the panic info
    activityManager.goToCrashReport();
  } else if (resume == BootResume::Silent && snapshotTarget == SILENT_REBOOT_TARGET_READER &&
             !APP_STATE.openEpubPath.empty()) {
    activityManager.goToReader(APP_STATE.openEpubPath);
  } else if (resume == BootResume::Silent && snapshotTarget == SILENT_REBOOT_TARGET_JOIN_NETWORK) {
    // Rebooted on the way *into* File Transfer > Join Network for a fresh heap;
    // resume that flow directly instead of landing on home.
    activityManager.goToJoinNetwork();
  } else if (resume == BootResume::Silent && snapshotTarget == SILENT_REBOOT_TARGET_SETTINGS) {
    // Back out of the WiFi rows and the user is where they left off, not on Home.
    activityManager.goToSettings(SettingsSection::Network);
  } else if (resume == BootResume::Silent) {
    // target == home (or reader with no open book): land on home — don't fall
    // through to the sleep-wake "resume reader" logic, which fires on stale
    // openEpubPath + lastSleepFromReader from a prior session.
    activityManager.goHome();
  } else if (APP_STATE.openEpubPath.empty() || !APP_STATE.lastSleepFromReader ||
             (!isSharedBackPower && mappedInputManager.isPressed(MappedInputManager::Button::Back)) ||
             APP_STATE.readerActivityLoadCount > 0) {
    // Boot to home screen if no book is open, last sleep was not from reader, back button is held, or reader activity
    // crashed (indicated by readerActivityLoadCount > 0)
    activityManager.goHome(HomeMenuItem::NONE, cleanInitialHome);
  } else {
    // Clear app state to avoid getting into a boot loop if the epub doesn't load
    const auto path = APP_STATE.openEpubPath;
    APP_STATE.openEpubPath = "";
    APP_STATE.readerActivityLoadCount++;
    APP_STATE.saveToFile();
    activityManager.goToReader(path, allowFastInitialReaderRefresh);
  }

  if (resume == BootResume::Silent) {
    // Block until the first paint physically completes. refreshDisplay()
    // waits on the panel BUSY pin so when this returns the user can see the
    // new activity. Without the wait, an edge captured by gpio.update()
    // during boot dispatches against an invisible Home and the default
    // selectorIndex=0 opens the most-recent book.
    activityManager.requestUpdateAndWait();
    // Absorb any button held at this point into currentState as a non-edge:
    // two gpio.update() calls separated by > InputManager's 5ms debounce
    // transition the held bit through lastDebounceTime into currentState
    // without setting pressedEvents, so the first loop()'s own gpio.update()
    // sees state == currentState and emits nothing.
    gpio.update();
    delay(10);
    gpio.update();
  }

  const bool held = mappedInputManager.isPowerHeld();
  const bool suppressHold = !isSilentReboot || suppressRestartPower;
  mappedInputManager.setPowerSuppressed(held && suppressHold);
  allowSleepAt = millis() + (isSilentReboot ? 0 : 2000);
  XpAppEvent bootInput{.kind = XP_APP_BOOT_INPUT_STATE};
  bootInput.value.boot_input = {static_cast<uint32_t>(allowSleepAt), static_cast<uint8_t>(suppressHold),
                                static_cast<uint8_t>(held)};
  xp_app_event(&bootInput);
#ifdef CROSSPOINT_UI_ORACLE
  uiOracleEnter(renderer, mappedInputManager);  // Test-only activity fixtures.
#endif
}

void loop() {
  // Emit the previous pass before the next pass can produce immediate SDK logs.
  drainLogs();
  activityManager.loop();
}
