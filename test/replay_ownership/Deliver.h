#pragma once
#include <PresentationSource.h>

#include <cstring>

// How the last native screens lent their detached rows. The frozen owners of these tests still do.
inline void deliverRows(DetachedRows& rows, PresentationSource::Use use, void* context, DetachedRows* detached) {
  if (detached) {
    detached->swap(rows);
    return;
  }
  PresentationRows source{&rows, [](void* p, uint8_t* out, int first, int count) {
                            const auto* data = static_cast<const DetachedRows*>(p)->band(first, count);
                            if (!data) return false;
                            if (out != data) memcpy(out, data, count * residentpanel::stride());
                            return true;
                          }};
  source.redrawScratch = rows.redrawScratch();
  use(context, source);
}
