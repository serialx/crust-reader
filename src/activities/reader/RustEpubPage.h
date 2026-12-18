#pragma once

#include <GfxRenderer.h>
#include <Memory.h>
#include <xp_epub_session.h>

#include "ClipSelectionActivity.h"
#include "activities/OwnedLegacyActivity.h"

namespace epubPage {

inline int32_t fontAscent(const GfxRenderer& renderer, int32_t font) { return renderer.getFontAscenderSize(font); }

}  // namespace epubPage
