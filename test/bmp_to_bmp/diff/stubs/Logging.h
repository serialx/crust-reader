#pragma once
#include "../trace.h"
#define LOG_ERR(origin, format, ...) trace.log(origin, format __VA_OPT__(, ) __VA_ARGS__)
