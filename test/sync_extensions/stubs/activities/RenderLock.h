#pragma once
#include <cassert>
struct RenderLock {
  static inline bool held;
  RenderLock() {
    assert(!held);
    held = true;
  }
  ~RenderLock() {
    assert(held);
    held = false;
  }
};
