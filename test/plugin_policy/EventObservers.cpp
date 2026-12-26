#include <Logging.h>
#include <xp_plugin.h>

// The host event drain still calls the native diagnostics retired by NETD.
extern "C" {
#include "../net_diagnostics/legacy/event.inc"
}
