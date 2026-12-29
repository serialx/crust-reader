#pragma once

#include <cstdio>

#include "../../rust/crates/crust-sim/native/boot.h"

// Mirror test/ui_screens/fault.py at the entry to UITheme::reload.
// The normal X3 load and any resave must already have finished.
inline void injectGridBeforeReload() {
  check(settings[Field::uiTheme] != 4, "Grid survived X3 load");
  settings[Field::uiTheme] = 4;
  std::puts("injected Grid before reload");
}
