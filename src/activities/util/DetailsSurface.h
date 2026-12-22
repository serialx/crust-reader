#pragma once
#include <xp_page_paint.h>
class ListBandPresentation;
struct DetailsFrame {
  const char* const* labels;
  const XpLoadedFonts** fonts;
  int32_t font;
};
#if FREEINK_DEVICE_X3
#include <PresentationSource.h>
struct DetailsCoverRows {
  void* owner;
  const DetachedRows::Operations* operations;
  void* storage;
};
struct DetailsCopy {
  DetailsCoverRows** cover;
  bool frozen;
};
bool prepareDetailsBands(void*, const DetailsFrame&, ListBandPresentation&, const XpUiScene&,
                         PresentationSource::Replay);
bool deliverDetailsBands(void*, const DetailsCopy&, PresentationSource::Use, void*, DetachedRows*, bool);
#endif
bool takeDetailsCover();
