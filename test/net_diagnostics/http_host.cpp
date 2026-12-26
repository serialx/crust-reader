#include <Arduino.h>
#include <Logging.h>
#include <xp_http_transfer.h>

extern "C" {
#define diagnostic xp_test_http_diagnostic
#include "legacy/http.inc"
#undef diagnostic
}
