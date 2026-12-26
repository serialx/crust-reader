#pragma once

#include "xp_ffi.h"
#include "xp_hal.h"

#ifdef __cplusplus
extern "C" {
#endif

// Native strings and progress records stay in their caller. The protocol
// borrows them and the stack session until close, including on a failed GET.
typedef struct {
  XpSyncSpan path, hash;
  const void* document;
  void* record;
} XpSyncLoan;
typedef struct {
  XpSyncSpan user, server;
  bool password;
  uint8_t server_type;
} XpKoAccount;
typedef struct {
  XpSyncSpan name, value;
} XpKoHeader;
typedef struct {
  size_t available, largest;
} XpKoHeap;
typedef struct {
  XpSyncSpan text;
  size_t inner;
  bool outer;
} XpKoPath;
typedef struct {
  XpSyncSpan filename, title, authors, extra, isbn, asin, series;
  float index;
  bool has_index;
} XpKoFields;
typedef struct {
  XpSyncSpan document, progress, xpath;
  XpKoFields metadata;
  XpSyncRich rich;
  float percentage;
  bool has_metadata, has_position;
} XpKoInput;
typedef struct {
  XpSyncSpan document, device, device_id;
  XpKoPath progress, xpath;
  int64_t timestamp;
  XpSyncRich rich;
  float percentage;
  bool has_position;
} XpKoOutput;
uint32_t xp_ko_login(bool);
#ifdef XP_APP_TEST
uint32_t xp_ko_test_progress(const void*, void*, bool);
typedef struct {
  void (*open)(void*, const void* document, void* record, bool put, XpSyncModel*, XpSyncTransport*);
  void (*close)(void*);
} XpProgressClient;
extern const XpProgressClient XP_PROGRESS_CLIENT;
#endif

typedef struct {
  XpSyncSpan user, server;
  bool credentials, kosync;
} XpSyncAccount;
typedef struct {
  size_t received;
  int status;
  bool complete, overflow;
} XpSyncReply;
XpSyncAccount xp_extension_account(void);
void* xp_extension_open(void);
void xp_extension_close(void*);
void xp_extension_heap(size_t*, size_t*);
bool xp_extension_begin(void*, XpSyncSpan);
XpSyncSpan xp_extension_custom(size_t index, bool value);
void xp_extension_header(void*, XpSyncSpan, XpSyncSpan);
void xp_extension_credential(void*, XpSyncSpan, bool basic);
XpSyncReply xp_extension_send(void*, const char*, uint8_t*, size_t, size_t);
bool xp_exchange_exists(const char*);
XpSyncSpan xp_exchange_read(void*, const char*, const char*, size_t);
void xp_exchange_release(void*);
void xp_exchange_sidecar(void*, const char*, const char*, size_t);
void xp_exchange_mkdir(const char*);
bool xp_exchange_save(const char*, XpSyncSpan);
bool xp_exchange_open(void*, const char*);
size_t xp_exchange_size(void*);
int xp_exchange_read_at(void*, size_t, uint8_t*, size_t);
void xp_exchange_close(void*);
void xp_exchange_mac(uint8_t*);
const XpHalTimeServices* xp_exchange_time(void);
XpHalClock* xp_exchange_clock(XpHalClockServices*);
uint32_t xp_exchange_age(void);
float xp_exchange_percentage(const void*);
void xp_exchange_set_document(void*, const void*);
void xp_exchange_log(uint8_t, int);

// Holds the render guard and native progress records from Upload to Release.
typedef struct {
  uint64_t storage[92];
} XpSleepUpload;

#ifdef __cplusplus
}
#endif
