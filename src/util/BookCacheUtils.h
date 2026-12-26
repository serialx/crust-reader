#pragma once

// Kept for the settings scanner, plugin event receiver and native file tables.
#ifndef XP_APP_TEST
extern "C" {
#endif
bool isBookCacheDirectoryName(const char* name);
void sleepImageChanged(const char* path);
#ifndef XP_APP_TEST
}
#endif
