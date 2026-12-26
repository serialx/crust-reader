#pragma once

#include "xp_sd_physical.h"

// Each call borrows initialized HalFile storage. Only the slot survives
// the call. Paths and buffers are synchronous loans on the loop task.
#ifdef __cplusplus
extern "C" {
#endif
bool xp_web_sd_exists(const char* path);
bool xp_web_sd_directory(const char* path);
bool xp_web_sd_mkdir(const char* path);
bool xp_web_sd_rmdir(const char* path);
bool xp_web_sd_remove(const char* path);
bool xp_web_sd_replace(const char* temporary, const char* path);
void xp_web_sd_ensure(const char* path);
bool xp_web_sd_open(XpSdFileSlot*, const char* path);
bool xp_web_sd_read_open(XpSdFileSlot*, const char* path);
bool xp_web_sd_create(XpSdFileSlot*, const char* path, const char* tag);
bool xp_web_sd_exclusive(XpSdFileSlot*, const char* path);
bool xp_web_sd_append(XpSdFileSlot*, const char* path);
bool xp_web_sd_opened(XpSdFileSlot*);
bool xp_web_sd_is_dir(XpSdFileSlot*);
size_t xp_web_sd_size(XpSdFileSlot*);
bool xp_web_sd_next(XpSdFileSlot*, XpSdFileSlot* entry);
size_t xp_web_sd_name(XpSdFileSlot*, char* name, size_t capacity);
size_t xp_web_sd_write(XpSdFileSlot*, const uint8_t* data, size_t size);
size_t xp_web_sd_available(XpSdFileSlot*);
void xp_web_sd_flush(XpSdFileSlot*);
bool xp_web_sd_close(XpSdFileSlot*);
#ifdef XP_APP_TEST
void xp_web_clear_cache(const char* path, const char* cache, bool deleted);
void xp_web_sleep_image_changed(const char* path);
#endif

#ifdef __cplusplus
}
#endif
