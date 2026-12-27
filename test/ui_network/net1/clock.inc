// 06a0849a4, WifiSelectionPhysical.cpp read and mark callbacks
[]() -> uint8_t { return SETTINGS.clockHasBeenSynced; },
[] { SETTINGS.clockHasBeenSynced = 1; },
