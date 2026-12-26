#pragma once
#include "HalStorage.h"

using nvs_handle_t = uint32_t;
constexpr int NVS_READWRITE = 1, ESP_OK = 0, ESP_ERR_NVS_NOT_FOUND = 1;
inline std::string nvsPath, pending;
inline int nvs_open(const char* ns, int, nvs_handle_t* h) {
  nvsPath = std::string(ns) + "/";
  *h = 1;
  card::event("open", nvsPath, 0, card::fault != "open");
  return card::fault == "open" ? 2 : 0;
}
inline int nvs_get_blob(nvs_handle_t, const char* name, uint8_t* out, size_t* n) {
  nvsPath += name;
  auto len = card::size(nvsPath);
  bool ok = card::fault != "read" && len <= *n;
  card::event("get", nvsPath, len, ok && card::files.contains(nvsPath));
  if (!ok) return 2;
  if (!card::files.contains(nvsPath)) return ESP_ERR_NVS_NOT_FOUND;
  memcpy(out, card::files.at(nvsPath).data(), len);
  *n = len;
  return ESP_OK;
}
inline int nvs_set_blob(nvs_handle_t, const char* name, const uint8_t* p, size_t n) {
  if (nvsPath != std::string("devid/") + name) std::abort();
  card::event("set", nvsPath, n, card::fault != "set");
  pending.assign(reinterpret_cast<const char*>(p), n);
  return card::fault == "set" ? 2 : ESP_OK;
}
inline int nvs_commit(nvs_handle_t) {
  card::event("commit", nvsPath, pending.size(), card::fault != "commit");
  if (card::fault == "commit") return 2;
  card::files[nvsPath] = pending;
  return ESP_OK;
}
inline void nvs_close(nvs_handle_t) { card::event("close", nvsPath, 0); }
