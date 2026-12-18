#pragma once
#include <xp_ui_text_settings.h>

#include <cassert>
#include <cstdint>
#include <cstdlib>
#include <functional>

extern "C" {
typedef struct {
  uintptr_t words[576];
} XpTextOwner;
bool fixture_text_enter(XpTextOwner*, uint8_t tab);
bool fixture_text_input(XpTextOwner*, const XpUiInput*);
void fixture_text_render(XpTextOwner*);
void fixture_text_release(XpTextOwner*);
bool inspect(XpTextOwner*, XpUiTextState*, XpUiReaderHitLayout*);
void activate(XpTextOwner*, int32_t);
void reject(XpTextOwner*, bool);
void populate(XpTextOwner*, uint16_t, int32_t);
}

struct TextScreen {
  XpTextOwner owner;
  XpUiTextState state{};
  XpUiReaderHitLayout hits{};
  bool ready = false;
  bool entered;

  explicit TextScreen(int tab) : entered(fixture_text_enter(&owner, tab)) { sample(); }
  ~TextScreen() { fixture_text_release(&owner); }
  void sample() { ready = inspect(&owner, &state, &hits); }
  void activateRow(int row) {
    activate(&owner, row);
    sample();
  }
  bool input(XpUiInput event) {
    bool close = fixture_text_input(&owner, &event);
    sample();
    return close;
  }
  void render() {
    fixture_text_render(&owner);
    sample();
  }
  void tap(XpUiRect r) {
    XpUiInput event{};
    event.touch_x = r.x + r.w / 2;
    event.touch_y = r.y + r.h / 2;
    event.touch_flags = XP_UI_TOUCH_PRESSED;
    input(event);
    event.touch_flags = XP_UI_TOUCH_RELEASED;
    input(event);
  }
};

struct WireText {
  const uint8_t* data;
  size_t length;
};
using Label = uint8_t (*)(void*, uint32_t, uint8_t (*)(void*, WireText), void*);
inline unsigned optionCount = 0;
inline std::function<void(int)> confirm;
extern "C" void popup(void*, WireText title, WireText, uint32_t count, int32_t selected, Label label, void* raw,
                      void (*choice)(void*, int32_t), void* context) {
  assert(title.length && selected >= 0 && selected < int(count));
  for (unsigned i = 0; i < count; ++i)
    assert(label(raw, i, [](void*, WireText t) -> uint8_t { return t.length != 0; }, nullptr));
  optionCount = count;
  confirm = [=](int index) { choice(context, index); };
}
inline int failCapacity = 0, allocations = 0, live = 0;
extern "C" uint8_t* reserve(uint8_t, size_t n) {
  ++allocations;
  if (n == failCapacity * sizeof(XpUiCommand)) return nullptr;
  ++live;
  return static_cast<uint8_t*>(malloc(n));
}
extern "C" void release(uint8_t, uint8_t* ptr) {
  --live;
  free(ptr);
}
