#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
typedef struct {
  void* ctx;
  bool (*read)(void*, size_t offset, uint8_t*, size_t len);
  size_t size;
} XpJsonInput;
typedef enum {
  XP_JSON_MISSING,
  XP_JSON_OBJECT,
  XP_JSON_ARRAY,
  XP_JSON_STRING,
  XP_JSON_NUMBER,
  XP_JSON_TRUE,
  XP_JSON_FALSE,
  XP_JSON_NULL
} XpJsonType;
typedef struct {
  size_t begin;
  size_t end;
  uint32_t kind;
} XpJsonSpan;

// A view borrows validated JSON bytes from its caller.
typedef struct {
  const uint8_t* data;
  size_t len;
  uint32_t kind;
} XpJsonView;
bool xp_json_license_document(const uint8_t*, size_t len, size_t sdkDepth);
void xp_json_write_string(const uint8_t*, size_t len, void*, void (*append)(void*, const uint8_t*, size_t));
bool xp_json_slice_document(const uint8_t*, size_t, XpJsonView*);
XpJsonView xp_json_slice_member(XpJsonView, const uint8_t*, size_t);
bool xp_json_slice_next(XpJsonView, size_t* cursor, XpJsonView*);
size_t xp_json_slice_count(XpJsonView);
bool xp_json_slice_pair(XpJsonView, size_t* cursor, XpJsonView* key, XpJsonView* value);
bool xp_json_slice_integer(XpJsonView, int64_t*);
void xp_json_slice_text(XpJsonView, void*, void (*append)(void*, const uint8_t*, size_t));

// Raw-source queries are used only by the host manifest fixture.
#ifdef XP_APP_TEST
bool xp_json_document(const XpJsonInput*, uint32_t depth, XpJsonSpan* root);
bool xp_json_member(const XpJsonInput*, XpJsonSpan, const uint8_t* key, size_t keyLen, XpJsonSpan* member);
bool xp_json_element(const XpJsonInput*, XpJsonSpan array, size_t* cursor, XpJsonSpan* element);
bool xp_json_cstring(const XpJsonInput*, XpJsonSpan, uint8_t* dest, size_t cap, size_t* length);
#endif
#ifdef __cplusplus
}
#endif
