#pragma once
// Log lines are not compared: the tags differ (PHTP/PCAT) and the Rust owner
// logs through its shell. The arguments are still evaluated.
#include "Oracle.h"
template <class... T>
inline void logged(const char*, const char*, const T&...) {}
#define LOG_ERR(tag, fmt, ...) logged(tag, fmt, ##__VA_ARGS__)
#define LOG_INF(tag, fmt, ...) logged(tag, fmt, ##__VA_ARGS__)
#define LOG_DBG(tag, fmt, ...) logged(tag, fmt, ##__VA_ARGS__)
