#include <HalStorage.h>

#include "Lifetime.h"

// Keep the parent binding out of the live translation unit. Each runs in a
// fresh process and borrows the same initial Rust allocation.
#define ko parent_store
#define xp_ko_store_read parent_read
#define xp_ko_store_assign parent_assign
#define xp_ko_save_begin parent_begin
#define xp_ko_save_end parent_end
#define LiveSync ParentSync
#define liveSync parentSync
#include <frozen/LiveSync.h>

#define RUN_SCENARIO runReference
#define STORE_CALLS <frozen/Calls.inc>
#include "Scenario.inc"
