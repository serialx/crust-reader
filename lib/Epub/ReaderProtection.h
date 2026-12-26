#pragma once
#include <ContentProtection.h>
#include <xp_app.h>
#include <xp_book.h>

#include <string>

namespace freeink::content {
// Probe only. The caller supplies aligned inline HalFile storage, constructs
// at stage 2 and destroys at stage 3, including after an unsuccessful open.
uint8_t readerProtectionIndex(void* storage, uint8_t stage, XpAppText path);
}  // namespace freeink::content
