#pragma once
#include <cassert>
#include <cstdint>

struct Slot {
  int16_t spaceXs = 3, spaceSm = 5, spaceMd = 8, spaceLg = 13, minTouchSize = 22, rowHeight = 59;
  int16_t listRowGap = 4, listInset = 15, listSidePadding = 18;
  uint8_t listRowRadius = 9, listSelectionStyle = 1, controlRadius = 17;
  struct {
    bool bold = false;
  } bodyText;
};

// Reusing a line height still publishes a new value. Every second call
// also overwrites the slot backing the previous-but-one publication.
const Slot& refreshSharedUiThemeTokens(int16_t body) {
  static Slot slots[2];
  static unsigned count;
  assert(body == (count < 14 ? 21 : 37));
  auto& t = slots[count % 2];
  t = {};
  int16_t* sizes[] = {&t.spaceXs,   &t.spaceSm,    &t.spaceMd,   &t.spaceLg,        &t.minTouchSize,
                      &t.rowHeight, &t.listRowGap, &t.listInset, &t.listSidePadding};
  const auto change = count++ % 14;
  if (change >= 1 && change <= 9) *sizes[change - 1] += 300;
  if (change == 10) t.listRowRadius = 201;
  if (change == 11) t.listSelectionStyle = 2;
  if (change == 12) t.bodyText.bold = true;
  if (change == 13) t.controlRadius = 211;
  return t;
}
