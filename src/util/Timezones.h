#pragma once

extern "C" void xp_settings_apply_timezone();

namespace timezones {
inline void applyToClock() { xp_settings_apply_timezone(); }
}  // namespace timezones
