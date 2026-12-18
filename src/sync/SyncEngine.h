#pragma once
#include <xp_sync_exchange.h>

#include <string>

struct CrossPointPosition;

namespace syncEngine {
// Sync On Sleep. The reader records its book and position before sleep starts;
// syncOnSleep() runs after the reader has closed, when its memory is free.
void noteSleepBook(const std::string& bookPath, const CrossPointPosition& position);
// The reader may move a finished book while it closes; the recorded path follows it.
void sleepBookMoved(const std::string& from, const std::string& to);
bool sleepSyncPending();
void cancelSleepSync();

bool syncOnSleep(XpSleepUpload& upload);
void releaseSleepUpload(XpSleepUpload& upload);
}  // namespace syncEngine
