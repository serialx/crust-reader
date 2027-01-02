#pragma once
// Only the power rail is outside display_trace's fake EpdBus on WS397.
// The AXP2101 driver transactions have their own test in drivers/tests.
namespace freeink::axp2101 {
inline void setEpdPower(bool) {}
}  // namespace freeink::axp2101
