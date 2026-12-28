#pragma once
#include <Arduino.h>
void logPrintf(const char*, const char*, const char*, ...);
#define LOG_DBG(...) ((void)0)
#define LOG_INF(...) logPrintf("I", __VA_ARGS__)
#define LOG_ERR(...) logPrintf("E", __VA_ARGS__)
