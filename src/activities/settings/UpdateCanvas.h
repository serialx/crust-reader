#pragma once

#include <FreeInkApp.h>

#include <atomic>
#include <memory>
#include <string>
#include <vector>

#include "CpfontVersion.h"
#include "FontInstaller.h"
// JSON schema version of the fonts.json manifest. The canonical version for
// the build tooling lives in lib/EpdFont/scripts/cpfont_version.py. This
// firmware-side copy must be bumped manually when the firmware is updated to
// support a new manifest schema.
#define FONTS_MANIFEST_VERSION 1

#ifndef FONT_MANIFEST_URL
// Manifest + .cpfont assets are published by .github/workflows/release-fonts.yml
// to the crosspoint-fonts repo under the "sd-fonts-m<META>-b<BIN>" tag. The tag
// pattern must stay in sync with the workflow; it derives its version numbers
// from lib/EpdFont/scripts/cpfont_version.py.
#define FONT_MANIFEST_URL_STRINGIFY_INNER(x) #x
#define FONT_MANIFEST_URL_STRINGIFY(x) FONT_MANIFEST_URL_STRINGIFY_INNER(x)
#define FONT_MANIFEST_URL                                                                                           \
  "https://github.com/crosspoint-reader/crosspoint-fonts/releases/download/sd-fonts-m" FONT_MANIFEST_URL_STRINGIFY( \
      FONTS_MANIFEST_VERSION) "-b" FONT_MANIFEST_URL_STRINGIFY(CPFONT_VERSION) "/fonts.json"
#endif
#include <FreeInkUIGfxRenderer.h>
#include <freertos/semphr.h>
#include <xp_ui_updates.h>

#include "SdCardFontSystem.h"
#include "activities/RustActivityAdapter.h"
#include "network/OtaUpdater.h"

// The Rust session owns this storage until it has detached the last receipt.
struct UpdateCanvas {
  // Rust initializes and drops this prefix in place under the canvas lifetime.
  alignas(void*) unsigned char content[sizeof(void*) == 4 ? 544 : 864];
  const char* name;
  GfxRenderer& renderer;
  MappedInputManager& mappedInput;
  UpdateCanvas(const char*, GfxRenderer&, MappedInputManager&);
  ~UpdateCanvas();
  StaticSemaphore_t resourceMutexStorage{};
  SemaphoreHandle_t resourceMutex = xSemaphoreCreateRecursiveMutexStatic(&resourceMutexStorage);
  union {
    XpUiUpdateFeedback next{};
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
    // The active input bank is feedback. Reuse the build bank after publication.
    // The words behind it are the Record in updates/replay.rs.
    struct {
      XpUiListState list;
#if UINTPTR_MAX == UINT64_MAX
      uintptr_t record[15];
#else
      uint32_t record[18];
#endif
    } completed;
#endif
  };
  std::unique_ptr<XpUiCommand[]> commands;
  uint16_t capacity = 0;

  void forget();
  bool reserve(uint16_t);
  OtaUpdater updater;
  int clearedCount = 0, failedCount = 0;
  const char* latest = nullptr;
  static bool computeFileCrc32(const char* path, uint32_t& outCrc);
};
