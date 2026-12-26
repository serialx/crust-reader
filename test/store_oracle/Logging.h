#pragma once
#include <Arduino.h>

#include "test/settings_store/stubs/Logging.h"

#undef LOG_ERR
#undef LOG_DBG
#undef LOG_INF
#define RECORD(level, ...)               \
  do {                                   \
    card::Pause pause;                   \
    store_test::log(level, __VA_ARGS__); \
  } while (false)
#define LOG_ERR(...) RECORD("ERR", __VA_ARGS__)
#define LOG_DBG(...) RECORD("DBG", __VA_ARGS__)
#define LOG_INF(...) RECORD("INF", __VA_ARGS__)
