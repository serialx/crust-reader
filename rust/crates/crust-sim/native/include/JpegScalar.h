#pragma once
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

// JPEGDEC.h chooses its bit buffer width and enables NEON from host macros
// even with NO_SIMD. Select the C3 scalar layout for both translation units.
// Load system headers first and restore the host macros immediately after.
#pragma push_macro("__aarch64__")
#pragma push_macro("__arm64__")
#pragma push_macro("__x86_64__")
#undef __aarch64__
#undef __arm64__
#undef __x86_64__
#include <JPEGDEC.h>  // Keep after the architecture selection.
#pragma pop_macro("__x86_64__")
#pragma pop_macro("__arm64__")
#pragma pop_macro("__aarch64__")

static_assert(REGISTER_WIDTH == 32);
