#pragma once

#include <SdCardFontRegistry.h>

#include <cstddef>
#include <cstdint>

#ifdef XP_SD_FONT_CATALOG
using FontInstallCatalog = SdFontCatalog;
#else
using FontInstallCatalog = SdCardFontRegistry;
#endif

/// Shared utility for font installation (device download + browser upload).
/// Handles directory creation, file validation, deletion, and registry refresh.
class FontInstaller {
 public:
  enum class Error {
    OK,
    INVALID_FAMILY_NAME,
    INVALID_FILE,
    SD_WRITE_ERROR,
    MAX_FAMILIES_REACHED,
  };

  explicit FontInstaller(const FontInstallCatalog& registry);

  /// Validate a family name: alphanumeric + hyphen + underscore only, no path traversal.
  static bool isValidFamilyName(const char* name);

  /// Validate a .cpfont filename: ends with ".cpfont", no path separators or
  /// traversal sequences, basename uses only alphanumeric + hyphen + underscore
  /// + dot (only as the extension separator). Rejects "../foo.cpfont" and
  /// "evil/foo.cpfont".
  static bool isValidCpfontFilename(const char* name);

  /// Validate a vector font filename (.ttf/.otf, case-insensitive extension)
  /// with the same path-traversal and basename rules as isValidCpfontFilename.
  static bool isValidVectorFontFilename(const char* name);

  /// Ensure /<root>/<family>/ exists, where <root> is /.fonts (preferred) or /fonts.
  /// Re-uses the existing root if the family is already installed; otherwise
  /// creates it under FontInstallCatalog::defaultWriteRoot().
  bool ensureFamilyDir(const char* familyName);
  // Root has already been selected by the Rust upload policy.
  static bool ensureFamilyDirAt(const char* root, const char* familyName);

  /// Validate a .cpfont file on disk (check magic bytes).
  static bool validateCpfontFile(const char* path);

  /// Build the full SD path for a font file.
  /// Writes "/<root>/<family>/<filename>" to outBuf, choosing <root> the same
  /// way ensureFamilyDir does (existing install dir, else default-write root).
  void buildFontPath(const char* family, const char* filename, char* outBuf, size_t outBufSize) const;

  /// Delete a family directory and all .cpfont files in it.
  /// If the deleted family is the active reader font, clears the setting.
  static Error deleteFamily(const char* familyName, bool& changed);

  /// Check whether a family name already exists in the registry.
  bool isFamilyInstalled(const char* familyName) const;

 private:
  const FontInstallCatalog& registry_;

  static constexpr const char* CPFONT_MAGIC = "CPFONT\0";
  static constexpr size_t CPFONT_MAGIC_LEN = 8;
};
