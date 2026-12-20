#pragma once
#include <xp_page_paint.h>
class ListBandPresentation;
struct DetailsFrame {
  const char* const* labels;
  const XpLoadedFonts** fonts;
  int32_t font;
};
bool prepareDetailsBands(void*, const DetailsFrame&, ListBandPresentation&, const XpUiScene&);
bool takeDetailsCover();
