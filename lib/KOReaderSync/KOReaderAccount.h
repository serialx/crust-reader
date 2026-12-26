#pragma once
#include <cstdint>

// Rust owns this record. Only the SDK constructs and destroys the seven
// strings, in place at startup and exit.
namespace ko {
struct AccountSlots {
  alignas(uintptr_t) unsigned char slots[42 * sizeof(uintptr_t)];
  uint8_t options[6] = {0, 0, 1, 0, 1, 0};
};
extern "C" AccountSlots* xp_ko_storage();
extern AccountSlots* binding;
}  // namespace ko
