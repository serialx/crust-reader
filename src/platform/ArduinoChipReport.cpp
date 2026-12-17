#include <chip-debug-report.h>
#include <esp32-hal-log.h>

// Arduino main.cpp consults shouldPrintChipDebugReport() below debug.
// The reader keeps its false default. Resolve the dormant calls here so
// the linker leaves the report in the archive. Debug and verbose use it.
#if ARDUHAL_LOG_LEVEL < ARDUHAL_LOG_LEVEL_DEBUG
__attribute__((weak)) void printBeforeSetupInfo() {}
__attribute__((weak)) void printAfterSetupInfo() {}
#endif
