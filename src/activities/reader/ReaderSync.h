#pragma once

#include <xp_clippings.h>
#include <xp_http_transfer.h>
#include <xp_sync_exchange.h>
#include <xp_ui_koreader.h>

class GfxRenderer;
class MappedInputManager;
void sampleKoLayout(GfxRenderer&, MappedInputManager&, XpKoLayout&, int body, bool sync);

struct PresentationRows;
struct DetachedRows;
// Private reader adapter. The Rust activity owns Records from create through
// destroy. Read lends spans until adopt/release. Only the replay receipt can
// retain the activity pointer, and forget removes it under the render lock.
namespace readerSync {
struct Records;
struct Labels {
  char fallback[32], remote[64], local[64], device[80];
};
using Use = void (*)(void*, PresentationRows&);
using Replay = bool (*)(void*, Use, void*, DetachedRows*, bool);
struct Physical {
  Records* (*create)(XpSyncSpan);
  void (*destroy)(Records*);
  XpKoOptions (*options)(float);
  bool (*filename)();
  const XpHttpLeaves* (*http)();
  void (*stop)();
  bool (*hash)(Records&, bool, XpSyncSpan);
  const XpClippingTransport* (*clipOpen)(void*, const Records&);
  void (*clipClose)(void*);
  bool loanFrame;
  void (*read)(const Records&, bool, XpKoRecords&);
  void (*adopt)(Records&);
  void (*release)(Records&);
  void (*write)(Records&, XpSyncSpan, float, const XpSyncRich*);
  void (*metadata)(Records&, XpSyncSpan, XpSyncSpan, XpSyncSpan);
  void (*extended)(Records&, const XpKoMetadata*);
  XpSyncLoan (*loan)(Records&, bool put, bool alternate);
  void (*clearAlternate)(Records&);
  void (*orient)();
  int (*bodyFont)();
  void (*layout)(XpKoLayout*, int, bool);
  void (*format)(Labels&, const Records&, const char* const*, const XpSyncPosition&, const XpSyncPosition&, float);
  const uint8_t* icons[2];
  void (*forget)(void*);
  uint16_t (*bands)(void*, void*, Replay, void*, Use, void*, void*, bool, uint16_t, bool);
  const void* (*source)(void*);
  bool (*prepareHome)();
};
}  // namespace readerSync
extern "C" const readerSync::Physical XP_READER_SYNC;
