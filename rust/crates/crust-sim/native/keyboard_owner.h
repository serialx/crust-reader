#pragma once
#include "boot.h"

// The source is the first member of the Rust loan at keyboard/replay.rs:96.
// SLOT_SIZE and SLOT_ALIGN come from that build's Rust archive.
template <class Backing>
constexpr bool holdsKeyboard = sizeof(Backing) >= SLOT_SIZE && alignof(Backing) >= SLOT_ALIGN;

class KeyboardHardware {
  struct History {
    PresentationSource source;
    std::byte record[64];
  };
  static_assert(holdsKeyboard<History>);
  History history{};
  bool locked = false;

 public:
  bool ready() const { return true; }
  void textLock(bool acquire) {
    check(locked != acquire, "keyboard lock order");
    locked = acquire;
    call(acquire ? "keyboard.lock" : "keyboard.unlock");
  }
  ~KeyboardHardware() {
    static_assert(offsetof(KeyboardHardware, history) == 0);
    check(!locked, "keyboard still locked");
    renderer.forgetPresentation(&history.source);
    call("keyboard.forget");
  }
};
