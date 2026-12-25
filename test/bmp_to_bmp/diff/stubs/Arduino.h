#pragma once
#include "../trace.h"
inline void vTaskDelay(int) { trace.put('P'); }
