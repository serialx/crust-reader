// Test leaves provide fonts, storage and display; routing/build methods are read from production.
#include <FreeInkApp.h>
#include <xp_settings.h>
#include <xp_settings_table.h>
#include <xp_ui_text_settings.h>

#include <algorithm>
#include <cassert>
#include <cstdio>
#include <cstring>
#include <memory>
#include <type_traits>
#include <vector>

#include "Owner.h"
// Force a refused schema. The store oracle separately checks successful writes.
static unsigned saves;
extern "C" XpSettingsSpan xp_settings_save_begin(void*, XpStoreSink* sink, XpStorePersistOps* file) {
  *sink = {nullptr, [](void*, const uint8_t*, size_t) { return true; }};
  *file = {nullptr, [](void*, uint32_t) { return false; }};
  return [](void*, size_t) -> uint8_t* { return nullptr; };
}
extern "C" void xp_settings_save_end(void*, bool ok) {
  assert(!ok);
  ++saves;
}

namespace fui = freeink::ui;
struct Target : fui::DrawTarget {
  fui::DeviceContext deviceContext() {
    fui::DeviceContext d;
    d.width = 528;
    d.height = 792;
    d.hasTouch = true;
    return d;
  }
  fui::Size measureText(fui::FontId, const char* s, fui::TextStyle) const override {
    return {int16_t(strlen(s) * 8), 20};
  }
  int16_t lineHeight(fui::FontId) const override { return 20; }
  void fill(fui::Rect, fui::Paint, uint8_t, uint8_t) override {}
  void stroke(fui::Rect, fui::Paint, uint8_t, uint8_t, uint8_t) override {}
  void line(fui::Point, fui::Point, uint8_t, fui::Paint) override {}
  void triangle(fui::Point, fui::Point, fui::Point, fui::Paint) override {}
  void text(fui::Rect, const char*, fui::TextStyle) override {}
  void bitmap(fui::Rect, fui::BitmapRef, fui::BitmapMode, fui::Paint, fui::Rotation) override {}
};
// Frozen dc21f50f onTabAction body, routed by the pinned original SDK app.
struct Original {
  enum class Tab { Family, Size, Layout, Style };
  Tab tab_ = Tab::Family;
  fui::ListNav nav;
  struct {
    bool isActive() const { return false; }
  } optionPopup_;
  Target target;
  fui::FreeInkApp<> app{target, target.deviceContext()};
  unsigned haptics = 0, panels = 0;
  fui::ListNav& activeNav() { return nav; }
  void rebuildRowItems() {}
  void requestUpdate() { app.invalidate(); }
  void onTabAction(const int index) {
    if (optionPopup_.isActive()) return;
    if (tab_ != static_cast<Tab>(index)) {
      tab_ = static_cast<Tab>(index);
      rebuildRowItems();
      auto& n = activeNav();
      n.selected = 0;
      n.followOnBuild = true;
      requestUpdate();
    }
    app.clearTapFlash();
  }
  Original() {
    app.setScreen([](fui::Screen<32>& s, void*) {
      fui::TabItem tabs[4];
      const char* labels[] = {"Font", "Size", "Layout", "Style"};
      for (int n = 0; n < 4; ++n) {
        tabs[n].label = labels[n];
        tabs[n].value = n;
      }
      fui::TabBarProps p;
      p.tabs = tabs;
      p.count = 4;
      p.action = 2;
      fui::tabBar(s.frame(), {0, 0, 528, 50}, p);
    });
    app.on(
        2,
        [](const fui::ActionEvent& e, void* p) {
          auto& o = *static_cast<Original*>(p);
          ++o.haptics;
          o.onTabAction(e.value);
        },
        this);
    app.render({});
  }
  void tap() {
    fui::InputSnapshot i;
    i.touchX = 10;
    i.touchY = 10;
    i.touchPressed = true;
    app.route(i);
    i.touchPressed = false;
    i.touchReleased = true;
    app.route(i);
    assert(app.invalidated() && app.refreshHint() == fui::RefreshHint::Fast);
    app.render({});
    ++panels;
  }
};

unsigned requests, panels, haptics, loads;
TextScreen* stale;
extern "C" void update() { ++requests; }
extern "C" void lock_acquired() {}
extern "C" void unlock() {}
extern "C" void refresh(uint8_t mode) {
  assert(mode == XP_UI_FAST);
  ++panels;
}
extern "C" void feedback(uint8_t longPress) {
  assert(!longPress);
  ++haptics;
}
extern "C" void on_paint() {
  if (stale) stale->input({.released = XP_UI_CONFIRM});
}
extern "C" uint8_t* xp_settings_record() {
  // Match the alignment of vibration, so keyboardLayouts and BLE stay aligned.
  alignas(4) static uint8_t backing[1 + 704]{};
  auto* record = backing + 1;
  static bool first = true;
  if (first) {
#define FIELD_OFFSET(field, offset, size) [[maybe_unused]] constexpr size_t field = offset;
    XP_SETTINGS_FIELDS(FIELD_OFFSET)
#undef FIELD_OFFSET
    record[fontPointSize] = 18;
    first = false;
  }
  return record;
}
extern "C" void storage(uint8_t op, void* slot, void* data) {
  switch (op) {
    case 0:
      *static_cast<void**>(data) = slot;
      break;
    case 1:
      break;
    case 3: {
      auto& l = *static_cast<XpUiTextLayout*>(data);
      auto& t = l.theme;
      t.safe = t.screen = l.bezel = {0, 0, 528, 1480};
      t.touch = 1;
      t.row_min = 30;
      t.row_gap = 3;
      t.row_padding = 5;
      t.spacing = 8;
      t.header_height = 40;
      t.tab_height = 50;
      t.top_padding = 4;
      l.preview_percent = 35;
      l.preview_padding = 10;
      l.side_padding = 10;
      l.tab_spacing = 4;
      l.underline = 1;
      break;
    }
    case 5:
      ++loads;
      break;
    default:
      assert(false);
  }
}
int main() {
  assert(!panels && !allocations);
  const XpUiInput choose{.released = XP_UI_CONFIRM};
  {
    TextScreen a(0);
    auto expected = a.state;
    auto effect = xp_ui_text_update(&expected, &choose);
    auto before = requests;
    a.input(choose);
    assert(!memcmp(&expected, &a.state, sizeof(expected)) && requests == before + effect.invalidate);
    populate(&a.owner, 2, 1);
    a.input(choose);
    assert(loads == 1);
    assert(saves == 1);
    assert(!a.ready);
  }
  {
    failCapacity = 32;
    auto before = requests;
    TextScreen a(0);
    assert(!a.entered && requests == before && !live);
    a.render();
    assert(!a.ready && requests == before && !live);
    failCapacity = 0;
  }
  {
    TextScreen a(0);
    stale = &a;
    a.render();
    assert(!a.ready && a.state.tab == 1);
    stale = nullptr;
    a.render();
    assert(a.ready && a.hits.generation == 2);
  }
  for (int ring : {0, 1}) {
    TextScreen a(0);
    populate(&a.owner, 20, ring);
    a.render();
    assert(a.ready);
    auto before = requests, p = panels, h = haptics;
    int n = allocations;
    Original o;
    o.nav.selected = ring;
    o.tap();
    a.tap(a.hits.controls[0].rect);
    assert(requests == before + 1);
    a.render();
    assert(allocations == n && panels - p == o.panels && haptics - h == o.haptics);
    assert(a.state.tab == 0 && a.state.tabs[0].selected == ring);
    auto old = loads;
    if (a.state.family == 0)
      a.activateRow(1);
    else
      a.activateRow(0);
    assert(loads == old + 1);
    if (a.state.family == 0) a.activateRow(1);
    a.render();
    old = loads;
    a.tap(a.hits.first_row);
    assert(loads == old + 1 && a.state.family == 0);
    populate(&a.owner, 20, 0);
    a.render();
    before = requests;
    a.tap(a.hits.controls[1].rect);
    assert(a.state.tab == 1 && !a.state.tabs[1].selected && requests == before + 1);
    a.render();
    before = requests;
    a.input({.swipe = 1});
    assert(requests == before + 1);
    a.render();
  }
  for (bool painted : {false, true})
    for (bool cancel : {false, true}) {
      TextScreen a(0);
      if (painted) {
        a.render();
        assert(a.ready);
      }
      const auto p = panels, h = haptics, old = loads;
      populate(&a.owner, 20, 2);
      failCapacity = 48;
      a.render();
      assert(!a.ready && !live && panels == p);
      auto before = a.state;
      if (painted) a.tap(a.hits.first_row);
      a.input(choose);
      assert(loads == old && haptics == h && !memcmp(&before, &a.state, sizeof(before)));
      a.render();
      assert(!a.ready && panels == p);
      failCapacity = 0;
      if (cancel) {
        assert(a.input({.released = XP_UI_BACK}));
        continue;
      }
      a.input({.pressed = XP_UI_NAV_NEXT});
      assert(a.state.tabs[0].selected == before.tabs[0].selected);
      a.render();
      assert(a.ready && panels == p + 1);
      a.input({});
      a.input(choose);
      assert(loads == old + 1);
      a.activateRow(0);
    }
  assert(live == 0);
  puts("routed active-tab parity, stale publication and arena failure/recovery passed");
}
