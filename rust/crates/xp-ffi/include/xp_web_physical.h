#pragma once
// Each owner and its loans are confined to one synchronous request.
// A TLS client borrows a relay or fetch sink only for the duration of the call.
#include "xp_ffi.h"
#include "xp_plugin.h"
#include "xp_ui.h"
#include "xp_web.h"
#include "xp_web_storage.h"
#ifdef __cplusplus
extern "C" {
#endif
uint32_t xp_web_ticks();
void xp_web_yield();
void xp_web_watchdog();
bool xp_web_show_hidden();
bool xp_web_plugins_enabled();
void xp_web_sha1(XpWebText key, XpWebText guid, uint8_t* out);
const char* xp_web_hostname();
size_t xp_web_ip(bool ap, uint8_t* output);
uint32_t xp_web_radio_mode();
bool xp_web_station_connected();
void xp_web_wifi_awake();
void xp_web_delay(uint32_t ms);
void xp_web_transport_error(bool memory);
bool xp_web_sample_back(XpUiInput* input, uint8_t homeAction);
XpWebText xp_web_version();
XpWebText xp_web_family();
XpWebText xp_web_capabilities();
XpWebText xp_web_board();
int32_t xp_web_api();
int32_t xp_web_rssi();
int32_t xp_web_heap();
bool xp_web_vectors();
bool xp_web_sha256(XpWebText input, uint8_t* out);
const XpLoadedFonts* xp_web_font_registry(void*, bool* vectors);
bool xp_web_family_valid(const char* family);
bool xp_web_cpfont_valid(const char* name);
bool xp_web_vector_valid(const char* name);
bool xp_web_family_create(const char* root, const char* family);
bool xp_web_family_remove(const char* family, bool* save);
void* xp_web_plugins_new();
void xp_web_plugins_delete(void* p);
void xp_web_scan_begin(void* p, const char* const* roots, XpPluginLocationOps* ops);
size_t xp_web_scan_finish(void* p);
bool xp_web_scan_sample(void* p, size_t i, XpWebPluginEntry* out);
void xp_web_scan_keep(void* p, size_t to, size_t from);
XpWebText xp_web_manifest(void* p, const char* path, size_t limit);
bool xp_web_file_digest(XpSdFileSlot* slot, char* etag);
void* xp_web_schema_new(XpDictionaryRegistry* io);
void xp_web_schema_delete(void* p);
void xp_web_choices(XpSdChoices* choices);
size_t xp_web_schema_collect(void* p, const XpSdChoices* choices, const char* noto, const char* none);
void* xp_web_tls_new();
void xp_web_tls_delete(void* p);
void xp_web_tls_header(void* p, XpWebHeader h);
void* xp_web_crypto_new();
void xp_web_crypto_delete(void* p);
void xp_web_life_log(XpWebLifeLog event, uint32_t value);
void xp_web_file_log(void*, uint32_t event, XpWebText a, XpWebText b);
void xp_web_transfer_log(void*, uint32_t event, XpWebText x, XpWebText y, size_t a, size_t b, size_t c);
void xp_web_config_log(void*, uint32_t event, size_t count, XpWebText text);
void xp_web_plugin_log(void*, uint32_t event, XpWebText a, XpWebText b);
void xp_web_fetch_log(void* ctx, uint32_t event, size_t bytes, uint32_t elapsed, const char* text, bool connected);
void xp_web_job_log(void*, uint32_t event, uint32_t id, XpWebText plugin, XpWebText action);
void xp_web_font_log(void*, uint32_t event, XpWebText a, XpWebText b, size_t bytes, bool valid);
bool xp_web_serial(void*, uint8_t* bytes);
int32_t xp_web_decode(XpWebText text, uint8_t* out, size_t capacity);
void xp_web_setting(void* ctx, size_t index, bool readValue, XpWebSetting* out, uint16_t* labels);
XpWebText xp_web_option(void* ctx, size_t index, size_t option, uint16_t* label);
void xp_web_set_setting(void* ctx, size_t index, int32_t value, XpWebText text);
void xp_web_relay_prepare(void* ctx, XpWebText url, XpWebText method, XpWebText body);
XpWebHeader xp_web_relay_header(const void* headers, size_t index);
bool xp_web_relay_stream(void* ctx, uint8_t minor, XpRelaySink* sink, XpRelayPush push);
void xp_web_crypto_init(void* ctx);
uint8_t* xp_web_crypto_buffer(void* ctx, uint32_t slot, size_t n);
ptrdiff_t xp_web_crypto_call(void* ctx, uint32_t operation, XpWebText a, XpWebText b, XpWebText data, uint8_t* out,
                             size_t capacity);
XpWebText xp_web_crypto_output(void* ctx, uint32_t index);
XpWebText xp_web_crypto_error(void* ctx);
void xp_web_crypto_password(void* ctx, XpWebText text);
bool xp_web_crypto_encode(void* ctx, XpWebText bytes, XpWebText* output);
void xp_web_crypto_clear(void* ctx);
void xp_web_crypto_oom(void*, const char* operation);
void xp_web_fetch_prepare(void* ctx, uint32_t field, XpWebText bytes);
XpWebText xp_web_fetch_path(void* ctx, uint32_t slot);
void xp_web_fetch_directory(void*, XpWebText path);
XpWebFetchResult xp_web_fetch_run(void* ctx, size_t offset, const char* method, XpWebText body, void* sinkCtx,
                                  const XpWebFetchSink* callbacks);
void xp_web_fetch_configure(void*, void* client, const char* agent, uint32_t timeout, bool);
#ifdef __cplusplus
}
#endif
