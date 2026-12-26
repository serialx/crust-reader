#include <HalStorage.h>

#include "Lifetime.h"

// Keep the parent binding out of the live translation unit. Each runs in a
// fresh process with a separate backing record of the original size.
#define ko parent_store
#define xp_ko_storage parent_storage
#define xp_ko_store_read parent_read
#define xp_ko_store_assign parent_assign
#define xp_ko_save_begin parent_begin
#define xp_ko_save_end parent_end
#define LiveSync ParentSync
#define liveSync parentSync
#include <frozen/LiveSync.h>

namespace parent_store {
extern "C" AccountSlots* parent_storage() {
  static AccountSlots storage;
  return &storage;
}
}  // namespace parent_store

#define RUN_SCENARIO runReference
#define STORE_CALLS <frozen/Calls.inc>
#include "Scenario.inc"
