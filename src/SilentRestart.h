#pragma once

// ESP.restart() with an RTC_NOINIT flag that survives the reboot, so setup()
// skips the boot splash and routes straight to a destination. Used to clear
// heap fragmentation accumulated during a wifi session. The live frontlight
// state rides along in the same flag so the reboot is invisible: the light
// comes back exactly as it was, regardless of the Restore Light on Wake
// preference.

// Rust prepares first, paints its loading popup, then finishes synchronously.
// Without the popup the previous picture stays for 2-3 s, and a person's input
// reaches the next screen. On Home, Select would open the most recent book.
// False means sleep superseded restart; do not paint or finish.
bool prepareSilentRestartToHome();
bool prepareSilentRestartToReader();
void finishSilentRestart();

#ifdef XP_APP_TEST
void silentRestartToReader();  // currently-open EPUB (APP_STATE.openEpubPath)
#endif
bool prepareSilentRestartToSettings();  // settings screen
// Reboot into the File Transfer > Join Network flow on a pristine heap, so the
// WiFi + TLS working set has the contiguous RAM it needs on tight boards. A
// no-op on touch boards (a soft reset would cycle their externally-powered
// rails); the caller then proceeds without a reboot.
extern "C" bool xp_prepare_join_network();

// Reboots immediately after an activity releases exclusive raw storage. The
// RTC target ensures setup() lands on Home instead of resuming a reader.
// The popup comes between the two, as above.
bool prepareStorageHandoffRestart();
void finishStorageHandoffRestart();
