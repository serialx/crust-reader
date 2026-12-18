#pragma once
#include <xp_sync_exchange.h>

namespace syncEngine {
// The native progress record exists while Rust has a sleep request to map.
bool sleepSyncPending();
void cancelSleepSync();

bool syncOnSleep(XpSleepUpload& upload);
void releaseSleepUpload(XpSleepUpload& upload);
}  // namespace syncEngine
