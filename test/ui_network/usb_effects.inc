extern "C" uint8_t xp_test_usb_event(XpUiUsbState*, uint8_t, uint32_t);
extern "C" void xp_test_usb_flush();
extern "C" {
bool xp_usb_begin() { return Storage.beginUsbDrive(); }
void xp_usb_end() {
  xp_test_usb_flush();
  Storage.endUsbDrive();
}
uint8_t xp_usb_state() { return static_cast<uint8_t>(Storage.usbDriveState()); }
bool xp_usb_suspended() { return Storage.usbDriveHostSuspended(); }
bool xp_usb_disconnect() { return Storage.disconnectUsbDriveHost(); }
bool xp_usb_prepare_restart() { return true; }
void xp_usb_finish_restart() { restartToHomeAfterStorageHandoff(); }
void xp_usb_release_fonts() { sdFontSystem.releaseForStorage(renderer); }
void xp_usb_restore_fonts() {}
void xp_usb_layout(XpUiNetworkLayout*) { std::abort(); }
int16_t xp_usb_height(void*, uint32_t, int32_t, int16_t, uint8_t, uint8_t) { std::abort(); }
void xp_usb_draw(void*, const XpGlyphTarget*, const XpUiCommand*, XpUiRect) { std::abort(); }
}
void installUsb() {
  static auto legacy = appTestLegacy();
  static auto resources = appTestResources();
  static auto runtime = appTestRuntime();
  static auto epub = unexpectedEpubLeaves();
  static XpAppCompatibility compatibility{};
  runtime.render_lock = []() -> void* { return new RenderLock; };
  runtime.render_unlock = [](void* token) { delete static_cast<RenderLock*>(token); };
  runtime.notify_render = [] { record("paint"); };
  runtime.now_ms = millis;
  runtime.delay_ms = delay;
  epub.child_wait_paint = [] { record("paint-wait"); };
  epub.log = [](uint8_t level, XpAppText, XpAppText text) {
    xp_test_usb_flush();
    std::string message(reinterpret_cast<const char*>(text.data), text.len);
    if (level == 0)
      record(message.starts_with("Entering") ? "enter" : "exit");
    else
      record((level == 1 ? "ERR:USB:" : "INF:USB:") + message);
  };
  const XpAppPlatform platform{&legacy, &resources, &runtime, &epub};
  assert(xp_app_init(&platform, &compatibility) == XP_APP_OK);
}

// Seed the frozen timer and phase cases without replaying their earlier ticks.
struct UsbDriveActivity : Activity {
  XpUiUsbState model{};
  struct EnumRef {
    uint8_t& value;
    operator UsbDriveState() const { return static_cast<UsbDriveState>(value); }
    EnumRef& operator=(UsbDriveState s) {
      value = static_cast<uint8_t>(s);
      return *this;
    }
  } state{model.phase};
  uint8_t& preparing = model.preparing;
  uint8_t& startFailed = model.start_failed;
  uint8_t& restartRequested = model.restart_requested;
  uint8_t& forcedDisconnectRequested = model.forced_disconnect_requested;
  uint8_t& hostSuspendPending = model.host_suspend_pending;
  uint32_t& hostWaitStartedAt = model.host_wait_at;
  uint32_t& startFailureStartedAt = model.start_failure_at;
  uint32_t& forcedDisconnectRequestedAt = model.forced_disconnect_at;
  uint32_t& hostSuspendStartedAt = model.host_suspend_at;
  bool preventAutoSleep() { return xp_test_usb_event(&model, 3, 0); }
  void onEnter() {
    model.preparing = 1;
    xp_test_usb_event(&model, 0, 0);
  }
  void onExit() { xp_test_usb_event(&model, 1, 0); }
  void loop() { xp_test_usb_event(&model, 2, input.pressed | (input.home ? XP_UI_BACK : 0)); }
};
