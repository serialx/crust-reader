#pragma once
#include "../trace.h"
struct DiffDisplay {
  int getDisplayWidth() const { return trace.panelWidth; }
  int getDisplayHeight() const { return trace.panelHeight; }
};
inline DiffDisplay display;
