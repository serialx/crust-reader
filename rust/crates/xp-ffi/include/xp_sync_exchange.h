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
typedef struct {
  XpSyncAccount (*account)(void);
  void* (*open)(void);
  void (*close)(void*);
  void (*heap)(size_t*, size_t*);
  bool (*begin)(void*, XpSyncSpan);
  XpSyncSpan (*custom)(size_t index, bool value);
  void (*header)(void*, XpSyncSpan, XpSyncSpan);
  void (*credential)(void*, XpSyncSpan, bool basic);
  XpSyncReply (*send)(void*, const char*, uint8_t*, size_t, size_t);
} XpExtensionHttp;
extern const XpExtensionHttp XP_EXTENSION_HTTP;

typedef struct {
  const XpExtensionHttp* http;
  bool (*exists)(const char*);
  XpSyncSpan (*read)(void*, const char*, const char*, size_t);
  void (*release)(void*);
  void (*sidecar)(void*, const char*, const char*, size_t);
  void (*mkdir)(const char*);
  bool (*save)(const char*, XpSyncSpan);
  bool (*open)(void*, const char*);
  size_t (*size)(void*);
  int (*read_at)(void*, size_t, uint8_t*, size_t);
  void (*close)(void*);
  void (*mac)(uint8_t*);
  const XpHalTimeServices* (*time)(void);
  XpHalClock* (*clock)(XpHalClockServices*);
  uint32_t (*age)(void);
  float (*percentage)(const void*);
  void (*set_document)(void*, const void*);
  void (*log)(uint8_t, int);
} XpSyncExchange;
extern const XpSyncExchange XP_SYNC_EXCHANGE;

// Holds the render guard and native progress records from Upload to Release.
typedef struct {
  uint64_t storage[92];
} XpSleepUpload;

#ifdef __cplusplus
}
#endif
