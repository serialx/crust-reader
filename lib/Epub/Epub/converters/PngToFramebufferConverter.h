#pragma once

#include <HalStorage.h>
#include <xp_ffi.h>

class GfxRenderer;
namespace PngToFramebufferConverter {
void* lendOverlay(GfxRenderer& renderer, HalFile* file, XpPngServices* out);
}
