#pragma once

// Inside the host ListBandPresentation. Keep its strip allocator, but retain
// the supplied page painter so real paintRows composes the parent first.
using Raster = bool (*)(void*, const XpGlyphTarget&);
Raster raster = nullptr;
void* rasterOwner = nullptr;
bool invert = false;
bool prepareRaster(Raster paint, void* owner, Release release, uint8_t* shared = nullptr) {
  assert(!release && !shared);
  raster = paint;
  rasterOwner = owner;
  scratch = makeUniqueNoThrow<uint8_t[]>(residentpanel::bandBytes());
  return scratch != nullptr;
}
