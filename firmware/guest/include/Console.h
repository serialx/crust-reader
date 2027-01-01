#pragma once
extern "C" uint8_t board_capacity();
extern "C" uint8_t board_ble_restart(uint8_t, uint8_t);
extern "C" bool board_sleep(bool, uintptr_t*, uint8_t);
uint8_t serviceConsole(uint8_t) { return 0; }
#ifdef ENABLE_SERIAL_CONTROL
uint8_t serviceControlConsole(uint8_t pending) { return serviceConsole(pending); }
#endif
