#pragma once
extern "C" uint8_t board_capacity();
extern "C" uint8_t board_ble_restart(uint8_t, uint8_t);
extern "C" bool board_sleep(bool, uintptr_t*, uint8_t);
extern "C" int32_t board_read();
extern "C" uint32_t board_available();
extern "C" void board_write(const void*, size_t);
extern "C" bool board_screenshot_requested();
extern "C" uint32_t board_requested();
extern "C" uint32_t board_completed();

// The product's serial protocol and screenshot templates need only this
// byte stream. Rust owns the USB receiver and serializes diagnostic lines.
struct Console {
  int available() const { return board_available(); }
  int read() const { return board_read(); }
  size_t write(const uint8_t* bytes, size_t n) const {
    board_write(bytes, n);
    return n;
  }
  template <class... Args>
  void printf(const char* format, Args... args) const {
    char text[128];
    const int n = snprintf(text, sizeof(text), format, args...);
    if (n > 0 && size_t(n) < sizeof(text)) board_write(text, size_t(n));
  }
};
inline constexpr Console console;
