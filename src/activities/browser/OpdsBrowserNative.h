#pragma once
// Native leaves of the Rust OPDS browser (rust/crates/xp-ffi/src/app/catalog/opds/native.rs).
#include <LibraryBuilder.h>
#include <xp_app.h>

#include <cstddef>
#include <cstdint>

typedef struct {
  const uint8_t* data;
  size_t len;
} XpOpdsText;

// Field order matches the Rust Physical struct.
struct XpOpdsBrowser {
  bool (*license)(void*, const uint8_t*, size_t);
  XpOpdsText (*license_field)(const void*, uint32_t);
  void (*license_drop)(void*);
  void (*user_key)(const uint8_t*, size_t, uint8_t*);
  size_t (*keygen)(uint8_t*);
  size_t (*encode)(const uint8_t*, size_t, uint8_t*, size_t);
  int32_t (*decode)(const uint8_t*, size_t, uint8_t*, size_t);
  bool (*unwrap)(const uint8_t*, const uint8_t*, uint8_t*);
  const char* fulfill_url;
  const char* unlock_url;
  const char* enroll_url;
  const char* release_key;
  void (*log)(uint32_t, const char*, const char*, int32_t);
};

extern "C" const XpOpdsBrowser XP_OPDS_BROWSER;
