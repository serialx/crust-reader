#pragma once

#include <ContentProtection.h>
#include <Print.h>
#include <xp_epub_session.h>

#include <memory>
#include <optional>
#include <string>
#include <utility>
#include <vector>

#include "Epub/BookMetadataCache.h"
#include "Epub/css/CssParser.h"

// Home reserves this owner before reading the source. Sleep already has
// the resolved directory. Neither path owns a parser or a metadata cache.
class Epub {
  friend struct SourceCoverFiles;
  struct CoverContext;
  std::string filepath;
  std::string cachePath;

 public:
  explicit Epub(std::string path) : filepath(std::move(path)) {}
  void setCachePath(const char* cache) { cachePath.assign(cache); }
  // The Rust loader has already resolved the identity and migrated any legacy directory.
  struct ResolvedCache {};
  Epub(ResolvedCache, const char* path, const char* cache) : filepath(path), cachePath(cache) {}

  const std::string& getCachePath() const;
  const std::string& getPath() const;
  std::string getCoverBmpPath(bool cropped = false, bool originalThresholds = false) const;
  std::string getThumbBmpPath(int height) const;

  // The chapter oracle and vector-font adapter still declare item readers.
  bool readItemContentsToStream(const std::string& itemHref, Print& out, size_t chunkSize, bool allowEarlyStop = false,
                                bool* outOfMemory = nullptr) const;
  bool getItemSize(const std::string& itemHref, size_t* size) const;
};
