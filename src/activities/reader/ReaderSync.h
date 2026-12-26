#pragma once

#include <xp_clippings.h>
#include <xp_http_transfer.h>
#include <xp_sync_exchange.h>
#include <xp_ui_koreader.h>

class GfxRenderer;
class MappedInputManager;
void sampleKoLayout(GfxRenderer&, MappedInputManager&, XpKoLayout&, int body, bool sync);

// Reader drawing, settings and radio operations. Device text is borrowed only for format.
namespace readerSync {
struct Labels {
  char fallback[32], remote[64], local[64], device[80];
};
struct Physical {
  XpKoOptions (*options)(float);
  bool (*filename)();
  const XpHttpLeaves* (*http)();
  void (*stop)();
  bool loanFrame;
  void (*orient)();
  int (*bodyFont)();
  void (*layout)(XpKoLayout*, int, bool);
  void (*format)(Labels&, const char*, float, const char* const*, const XpSyncPosition&, const XpSyncPosition&, float);
  const uint8_t* icons[2];
  void (*forget)(void*);
  bool (*bands)();
  const void* (*source)(void*);
  bool (*prepareHome)();
};
}  // namespace readerSync
extern "C" const readerSync::Physical XP_READER_SYNC;
