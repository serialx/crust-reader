#pragma once
#include <cstdint>

// The frozen C++ setters used to call two trivial exports, now Rust-only.
inline uint8_t xp_sync_server_type(uint8_t v) { return v <= 2 ? v : 1; }
inline uint8_t xp_sync_behavior(uint8_t v) { return v <= 1 ? v : 0; }
