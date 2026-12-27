#pragma once

#if defined(ENABLE_SERIAL_CONTROL) && !defined(ENABLE_SERIAL_LOG)
#error "ENABLE_SERIAL_CONTROL requires ENABLE_SERIAL_LOG"
#endif

#ifdef ENABLE_SERIAL_CONTROL
namespace SerialControl {
// One-shot diagnostic. The latch survives ESP.restart until setup consumes it.
bool sleepRestartArmed();
bool consumeSleepRestart();
void beginFrame();
void endFrame();
// Called from the existing console service. True delegates a screenshot to it.
bool serviceInput();
void captureFinished();
}  // namespace SerialControl
#endif
