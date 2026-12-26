// d490e7a90, WifiSelectionPhysical.cpp read and mark callbacks
[]() -> uint8_t { return SETTINGS.clockHasBeenSynced; },
[] { SETTINGS.clockHasBeenSynced = 1; },
