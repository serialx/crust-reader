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
  void (*open)(void*, const void* document, void* record, bool put, XpSyncModel*, XpSyncTransport*);
  void (*close)(void*);
} XpProgressClient;
extern const XpProgressClient XP_PROGRESS_CLIENT;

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
  const XpProgressClient* progress;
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

// The native pending book, render lock and response live in storage only
// between the Upload and Release phases. The Rust caller never moves it.
typedef struct {
  XpSyncLoan get;
  XpSyncSpan account;
  void* local;
  bool clipped;
  uint64_t storage[112];
} XpSleepUpload;

#ifdef __cplusplus
}
#endif
