#pragma once
// C++ resources must be live before binding the application's one platform table.
namespace {
bool retainScreen, recovery;
uint8_t networkBoot;
enum class WifiExit : uint8_t { Home = 1, Join = 2, Reader = 16, Settings = 32 };
constexpr uint8_t SuppressPower = 4, LightOn = 8;
bool returningTo(WifiExit page) { return networkBoot & static_cast<uint8_t>(page); }
}  // namespace
extern "C" uint8_t board_network_boot();
extern "C" void board_network_arm(uint8_t, bool, bool);

static bool prepareNetworkRestart(WifiExit target) {
  if (sleepInProgress) return false;
  if (target == WifiExit::Home) LOG_DBG("MAIN", "Silent restart (target=home)");
  board_network_arm(static_cast<uint8_t>(target), mappedInputManager.suppressPowerAfterRestart(), Frontlight.isOn());
  return true;
}

bool prepareSilentRestartToHome() { return prepareNetworkRestart(WifiExit::Home); }
extern "C" bool xp_prepare_join_network() { return prepareNetworkRestart(WifiExit::Join); }
bool prepareSilentRestartToSettings() { return prepareNetworkRestart(WifiExit::Settings); }
bool prepareSilentRestartToReader() { return prepareNetworkRestart(WifiExit::Reader); }

extern "C" void guest_bind(bool mounted) {
  networkBoot = board_network_boot();
  gpio.begin();
  powerManager.begin();
  halClock.begin();
  halTiltSensor.begin();
  if (mounted) {
    // src/main.cpp:941-947. GPIO0 is a strap on the S3 X4 models.
#if FREEINK_DEVICE_X4PRO || FREEINK_DEVICE_X4CLASSIC
    recovery = board_button_wake() && mappedInputManager.isPressed(MappedInputManager::Button::Down);
#elif !FREEINK_DEVICE_PAPERMONO && !FREEINK_DEVICE_PICCO
    recovery = board_button_wake() && mappedInputManager.isPressed(MappedInputManager::Button::Up);
#endif
    APP_STATE.loadFromFile();
    SETTINGS.loadFromFile();
    timezones::applyToClock();
    xp_recent_load();
    I18N.setLanguage(static_cast<Language>(SETTINGS.language));
    ko::load();
    xp_servers_load();
    xp_tokens_load();
    xp_passphrases_load();
    UITheme::getInstance().reload();
    ButtonNavigator::setMappedInputManager(mappedInputManager);
    xp_plugin_refresh(SETTINGS.pluginsEnabled);
    time_t rtc;
    if (halClock.utcNow(rtc)) trustedtime::adopt(rtc);
    trustedtime::init();
    bleturner::begin(pageturner::host, SETTINGS.ble);
    retainScreen = !networkBoot && board_retain(SETTINGS.shortPwrBtn == CrossPointSettings::SHORT_PWRBTN::SLEEP,
                                                APP_STATE.showBootScreen);
#if FREEINK_MCU_S3
    restorePreviewLight(networkBoot != 0, (networkBoot & LightOn) != 0);
#else
    Frontlight.begin(SETTINGS.frontlightBrightness, SETTINGS.frontlightWarmth, (networkBoot & LightOn) != 0);
    if (!Frontlight.present() && SETTINGS.doublePwrBtn == CrossPointSettings::PWR_FRONTLIGHT) {
      SETTINGS.doublePwrBtn = CrossPointSettings::IGNORE;
    }
#endif
  }
  setupDisplayAndFonts(retainScreen || networkBoot);
}

extern "C" void guest_launch(bool mounted, bool crash) {
  if (!mounted) {
    activityManager.goToFullScreenMessage("SD card error", EpdFontFamily::BOLD);
    return;
  }
  bool cleanHome = false;
  if (retainScreen) {
    APP_STATE.showBootScreen = true;
    APP_STATE.saveToFile();
    cleanHome = !Storage.exists(SLEEP_FRAME_FILE) || !loadSleepFrameBuffer();
  } else if (!networkBoot) {
    activityManager.goToBoot();
#if FREEINK_DEVICE_EEGO_A4
    cleanHome = BoardConfig::isEegoA4();
#endif
  }
  // The WS397 wake key is also Back. Holding it to wake must still resume
  // the reader (src/main.cpp:1123-1124,1147-1154).
#if FREEINK_MCU_S3
  const auto& keys = BoardConfig::ACTIVE.input;
  const bool sharedBackPower = keys.back == keys.power && keys.back != BoardConfig::PIN_UNASSIGNED;
#else
  constexpr bool sharedBackPower = false;
#endif
  if (recovery) {
    xp_app_sd_recovery();
  } else if (crash) {
    activityManager.goToCrashReport();
  } else if (returningTo(WifiExit::Reader) && !APP_STATE.openEpubPath.empty()) {
    activityManager.goToReader(APP_STATE.openEpubPath);
  } else if (returningTo(WifiExit::Settings)) {
    activityManager.goToSettings(SettingsSection::Network);
  } else if (returningTo(WifiExit::Join)) {
    activityManager.goToJoinNetwork();
  } else if (networkBoot) {
    activityManager.goHome();
  } else if (APP_STATE.openEpubPath.empty() || !APP_STATE.lastSleepFromReader ||
             (!sharedBackPower && mappedInputManager.isPressed(MappedInputManager::Button::Back)) ||
             APP_STATE.readerActivityLoadCount) {
    activityManager.goHome(HomeMenuItem::NONE, cleanHome);
  } else {
    auto path = std::move(APP_STATE.openEpubPath);
    APP_STATE.openEpubPath.clear();
    ++APP_STATE.readerActivityLoadCount;
    APP_STATE.saveToFile();
    activityManager.goToReader(std::move(path), retainScreen && !cleanHome && gpio.deviceIsX3());
  }
  if (networkBoot) {
    // Consume a held key after the first real paint, as in src/main.cpp.
    activityManager.requestUpdateAndWait();
    gpio.update();
    board_delay(10);
    gpio.update();
  }
  const bool suppress = !networkBoot || (networkBoot & SuppressPower);
  const bool held = mappedInputManager.isPowerHeld();
  mappedInputManager.setPowerSuppressed(held && suppress);
  XpAppEvent input{.kind = XP_APP_BOOT_INPUT_STATE};
  input.value.boot_input = {board_millis() + (networkBoot ? 0u : 2000u), static_cast<uint8_t>(suppress),
                            static_cast<uint8_t>(held)};
  xp_app_event(&input);
#ifdef CROSSPOINT_UI_ORACLE
  uiOracleEnter(renderer, mappedInputManager);
#endif
}

extern "C" bool board_network_oom();
extern "C" void guest_clock_note();
extern "C" void guest_frame() {
  guest_clock_note();
#ifdef ENABLE_SERIAL_CONTROL
  SerialControl::beginFrame();
#endif
  activityManager.loop();
  if (board_network_oom()) {
    // Leaving an update or catalog with the station active requests a silent
    // reboot. Return the radio heap before replacing that screen, or the
    // reboot consumes the error message before its first paint.
    if (board_wifi_active()) board_disconnect(true);
    activityManager.goToFullScreenMessage(tr(STR_MEMORY_ERROR));
  }
#ifdef ENABLE_SERIAL_CONTROL
  SerialControl::endFrame();
#endif
}

extern "C" bool guest_render() {
  if (UITheme::getInstance().themeChangePending()) return false;
  RenderLock lock;
  display.setInverted(SETTINGS.screenInverted != 0);
  XpAppRenderToken token{&lock};
  xp_app_render(&token);
  return true;
}
