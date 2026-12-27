// Frozen at 04e687b6b. Only the exercises in Driver.cpp use these bindings.
#include "event.inc"
std::string text(const XpPluginSpan span) { return {reinterpret_cast<const char*>(span.data), span.len}; }

#include "title.inc"
const XpPluginPhysical physical{
#include "readme.inc"
};
bool xp_web_family_remove(const char* family, bool* save) {
  *save = false;
  if (!FontInstaller::isValidFamilyName(family)) return false;
  bool found = false;
  for (const auto* root : {FontInstallCatalog::FONTS_DIR_HIDDEN, FontInstallCatalog::FONTS_DIR_VISIBLE}) {
    char dir[160];
    snprintf(dir, sizeof(dir), "%s/%s", root, family);
    if (!Storage.exists(dir)) continue;
    if (!Storage.removeDir(dir)) {
      LOG_ERR("FONT", "Failed to remove family dir: %s", dir);
      return false;
    }
    found = true;
  }
  if (found && strcmp(SETTINGS.sdFontFamilyName, family) == 0) {
    SETTINGS.sdFontFamilyName[0] = 0;
    SETTINGS.fontPointSize = snapToNearestPointSize(BUILTIN_READER_POINT_SIZES, std::size(BUILTIN_READER_POINT_SIZES),
                                                    SETTINGS.fontPointSize);
    *save = true;
  }
  return true;
}
