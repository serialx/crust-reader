#pragma once

// Setup is the only native caller. Home and Library read the Rust owner directly.
extern "C" bool xp_recent_load();
