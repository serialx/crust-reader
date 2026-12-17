#pragma once
#include "Client.h"
inline struct {
  int hostByName(const char*, IPAddress&) { return 1; }
} Network;
