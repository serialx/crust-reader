#include "SdCardFontSystem.h"

#include <GfxRenderer.h>
#include <Logging.h>
#include <VectorFontSupport.h>

#include <cstdio>

#include "CrossPointSettings.h"
#include "fontIds.h"

namespace {
XpSdSettings fontRequest() {
  XpSdSettings request{};
  SdCardFontSystem::fontSettingsEffect(XP_SD_BORROW_SETTINGS, request);
#if CROSSPOINT_VECTOR_FONTS
  request.ui_family = SETTINGS.uiFontFamilyName;
#endif
  return request;
}
}  // namespace

void SdCardFontSystem::begin(GfxRenderer& renderer) {
  registry_.bind(renderer.getFontMap().raw());
  SETTINGS.sdFontIdResolver = [](void* ctx, const char* family, uint8_t points) {
    return static_cast<SdCardFontSystem*>(ctx)->resolveFontId(family, points);
  };
  SETTINGS.sdFontResolverCtx = this;
  auto request = fontRequest();
  XpSdContinuation token{};
  const auto* owner = registry_.raw();
  auto action = xp_sd_fonts_begin(owner, &request, &token);
  while (action != XP_SD_COMPLETE) {
    fontEffect(action, request, token, renderer);
    if (action == XP_SD_REJECTED) return;
    action = xp_sd_fonts_ensure(owner, &request, &token);
  }
#if CROSSPOINT_VECTOR_FONTS
  if (request.recover_ui) applyUiFont(renderer, SETTINGS.uiFontFamilyName);
#endif
}
bool SdCardFontSystem::supportsUiFont(const SdSystemFamily& family) {
  constexpr auto required = (1u << 8) | (1u << 10) | (1u << 12);
  return family.vector ? CROSSPOINT_VECTOR_FONTS : (family.sizes[0] & required) == required;
}

#if CROSSPOINT_VECTOR_FONTS
bool SdCardFontSystem::recoverUiFont(const GfxRenderer& renderer) {
  if (!xp_sd_ui_failed(renderer.getFontMap().raw())) return false;
  LOG_ERR("SDFS", "UI glyph load failed in %s; using built-in fonts", uiFamily_);
  return applyUiFont(renderer, "");
}
#endif

bool SdCardFontSystem::applyUiFont(const GfxRenderer& renderer, const char* name) {
#if CROSSPOINT_VECTOR_FONTS
  uiVector_.store(false, std::memory_order_relaxed);
#endif
  constexpr int32_t ids[] = {SMALL_FONT_ID, UI_10_FONT_ID, UI_12_FONT_ID};
  const bool ok = xp_sd_bind_ui(renderer.getFontMap().raw(), name, ids);
  bool vector = false;
#if CROSSPOINT_VECTOR_FONTS
  if (ok) {
    const auto family = registry_.findFamily(name);
    vector = family && family->vector;
  }
#endif
  uiFontBound(name, ok, vector);
  return ok;
}

void SdCardFontSystem::uiFontBound(const char* name, bool success, [[maybe_unused]] bool vector) {
#if CROSSPOINT_VECTOR_FONTS
  uiVector_.store(success && vector, std::memory_order_relaxed);
#endif
  if (success) {
    if (name != uiFamily_) std::snprintf(uiFamily_, sizeof(uiFamily_), "%s", name);
    return;
  }
  uiFamily_[0] = 0;
  LOG_ERR("SDFS", "UI font '%s' missing or failed to load; using built-in", name);
}

void SdCardFontSystem::releaseForStorage(const GfxRenderer& renderer) {
#if CROSSPOINT_VECTOR_FONTS
  uiVector_.store(false, std::memory_order_relaxed);
#endif
  xp_sd_release_for_storage(renderer.getFontMap().raw());
  uiFamily_[0] = 0;
}

void SdCardFontSystem::ensureLoaded(const GfxRenderer& renderer) {
  auto request = fontRequest();
  if (!xp_sd_fonts_apply(registry_.raw(), &request)) {
    fontSettingsEffect(XP_SD_REJECTED, request);
    return;
  }
#if CROSSPOINT_VECTOR_FONTS
  if (request.recover_ui) applyUiFont(renderer, SETTINGS.uiFontFamilyName);
#endif
}
void SdCardFontSystem::fontEffect(XpSdAction action, XpSdSettings& request, XpSdContinuation&, GfxRenderer&) {
  if (action == XP_SD_PERSIST_SETTINGS) {
    SETTINGS.saveToFile();
    return;
  }
  fontSettingsEffect(action, request);
}

void SdCardFontSystem::fontSettingsEffect(XpSdAction action, XpSdSettings& request) {
  switch (action) {
    case XP_SD_BORROW_SETTINGS:
      request = {SETTINGS.sdFontFamilyName,
                 &SETTINGS.fontPointSize,
                 {SMALL_FONT_ID, UI_10_FONT_ID, UI_12_FONT_ID},
                 CROSSPOINT_VECTOR_FONTS};
      break;
    case XP_SD_PERSIST_SETTINGS:
    case XP_SD_REJECTED:
      LOG_ERR("SDFS", "Rejected font continuation");
      break;
    case XP_SD_COMPLETE:
#ifdef XP_APP_TEST
    case XP_SD_PREPARE_VECTOR:
    case XP_SD_UNLOAD_VECTOR:
    case XP_SD_LOAD_VECTOR:
#endif
      break;
  }
}
int SdCardFontSystem::resolveFontId(const char* family, uint8_t) const {
  return registry_.fontId(family ? family : "");
}
