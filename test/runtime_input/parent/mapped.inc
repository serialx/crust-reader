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
    if (fullButtons) snapshot->front_pressed = mappedInputManager.getPressedFrontButton();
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
