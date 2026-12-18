#pragma once

#include <xp_ui_catalog.h>

namespace catalog {
enum class Input : uint8_t { Ignore, Search, Retry, Cancel };
enum class Event : uint8_t {
  Address,
  WifiResult,
  SearchResult,
  Pump,
  Prepare,
  FreeHeap,
  LargestBlock,
  GetResult,
  Finish,
  Exit,
  Progress,
  WifiStatus,
  WifiAllocated,
  KeyboardAllocated,
  BeginDownload
};
enum class Command : uint8_t {
  None,
  PickWifi,
  Browse,
  Retry,
  WifiCancelled,
  Search,
  Redraw,
  Cancel,
  CancelForHome,
  ReleaseCaches,
  CheckBlock,
  Get,
  Post,
  ReadStatus,
  Complete,
  Cancelled,
  Home,
  DownloadFailed,
  RequestTooLarge,
  DisconnectAndRestart,
  CheckAddress,
  Push,
  MemoryError
};

inline Command next(Event event, uint32_t value = 0, uint32_t extra = 0, XpUiCatalogState* ui = nullptr,
                    uint32_t now = 0) {
  return static_cast<Command>(xp_ui_catalog_network(ui, static_cast<uint8_t>(event), value, extra, now));
}
}  // namespace catalog
