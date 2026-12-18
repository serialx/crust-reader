#pragma once
#include "xp_ffi.h"

// Each loan constructs one native context in Rust's aligned stack storage.
// Only the fields for this activity are populated. The app loop keeps the
// activity alive across render waits. No callback or descriptor escapes.
typedef struct {
  XpOtaServices api;
  XpOtaState* state;
  const char* current;
} XpReleaseCheck;
typedef struct {
  XpOtaServices api;
  XpOtaState* state;
} XpReleaseInstall;
typedef struct {
  XpFlashServices api;
  size_t limit;
} XpImageValidation;
typedef struct {
  XpFlashServices api;
  XpBootServices boot;
} XpImageWrite;

typedef struct XpUiFirmware {
  void* activity;
  void* mutex;
  void (*lock)(void*, bool);
  void (*check)(void*, void*, XpReleaseCheck*);
  void (*install)(void*, void*, XpReleaseInstall*);
  bool (*validate)(void*, void*, XpImageValidation*);
  void (*write)(void*, void*, XpImageWrite*);
  void (*destroy)(void*);
  uint32_t result;  // UINT32_MAX if preflight failed or no job ran.
} XpUiFirmware;
