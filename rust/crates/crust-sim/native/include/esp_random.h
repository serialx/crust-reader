#pragma once
#include "../boot.h"

inline void esp_fill_random(void*, size_t) { unserved("esp_fill_random"); }
