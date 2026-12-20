#pragma once

#include <ContentProtection.h>
#include <Print.h>
#include <xp_epub_session.h>

#include <memory>
#include <optional>
#include <string>
#include <unordered_map>
#include <vector>

#include "Epub/BookMetadataCache.h"
#include "Epub/css/CssParser.h"

class ZipFile;
struct XpBookIoServices;
struct XpBookDocumentServices;
struct XpBookMetadataServices;

class Epub {
  friend struct HomeBookStorage;
  friend struct SourceCoverFiles;

 public:
  struct SyncMetadata {
    std::string isbn;
    std::string asin;
    std::string series;
    std::optional<float> seriesIndex;
  };

 private:
  struct BorrowedBook {
    void* context;
    const XpEpubBookBorrow& callbacks;
    std::string language;
    int spineCount, tocCount;
    CssParser css;
    BorrowedBook(void* context, const XpEpubBookView& view, const XpEpubBookBorrow& callbacks);
  };
  std::optional<BorrowedBook> borrowedBook;
  bool requireOwned() const;
  // the ncx file (EPUB 2)
  std::string tocNcxItem;
  // the nav file (EPUB 3)
  std::string tocNavItem;
  // where is the EPUBfile?
  std::string filepath;
  // the base path for items in the EPUB file
  std::string contentBasePath;
  // Uniq cache key based on filepath
  std::string cachePath;
  // Spine and TOC cache
  std::unique_ptr<BookMetadataCache> bookMetadataCache;
  // CSS parser for styling
  std::unique_ptr<CssParser> cssParser;
  // CSS files
  std::vector<std::string> cssFiles;
  // Optional encrypted-entry accessor. Entries are decoded in memory and stay
  // encrypted at rest. Null when the accessor is not needed or unavailable.
  std::unique_ptr<freeink::content::ContentDecryptor> decryptor;
  // User-presentable reason the encrypted-entry accessor could not be opened.
  std::string protectionError;

#ifdef XP_APP_TEST
  bool loadMetadataFromSource(std::string& title, std::string& author);
#endif
  XpBookMetadataServices cacheServices() const;
  struct DocumentContext;
  static XpBookDocumentServices documentServices(DocumentContext&);
  struct ItemContext;
  static XpBookIoServices itemServices(ItemContext& context);
  struct CoverContext;
#ifndef ARDUINO
  bool generateBmp(CoverContext& context) const;
#endif

  bool findContentOpfFile(std::string* contentOpfFile, ZipFile* sharedZip = nullptr) const;
  bool parseContentOpf(BookMetadataCache::BookMetadata& bookMetadata, bool writeSpineEntries = true,
                       bool metadataOnly = false, ZipFile* sharedZip = nullptr, bool* missingCover = nullptr);
  bool openProtection();
  int findSpine(const std::string&, bool) const;
  bool parseTocNcxFile() const;
  bool parseTocNavFile() const;
  void discoverCssFilesFromZip();
  CssParser::ParseResult parseCssFiles(CssParser::CacheStatus existingCacheStatus) const;

 public:
  static std::string makeCachePath(const std::string& path, const std::string& cacheDir,
                                   const std::string& identitySourcePath, bool* identityRead = nullptr);
  static std::string findCachePath(const std::string& path, const std::string& cacheDir, bool* identified = nullptr);
  explicit Epub(std::string filepath, const std::string& cacheDir);
  // The Rust loader has already resolved the identity and migrated any legacy directory.
  struct ResolvedCache {};
  Epub(ResolvedCache, const char* path, const char* cache) : filepath(path), cachePath(cache) {}
  // The Rust owner outlives this facade and every shared native borrower.
  // Temporary query/render subset: docs/contributing/rust.md#reader-book-ownership.
  // Load/cache mutation, getPath/getTitle/getAuthor/getProtectionError, cover/thumbnail
  // and readItemContentsToBytes are ordinary-only; see that section for the full list.
  Epub(void* book, const XpEpubBookView& view, const XpEpubBookBorrow& callbacks);
  // Sync resolves and creates the cache directory before borrowing. Its
  // original path remains available for the separate metadata ZIP pass.
  void borrowForSync(void* book, const XpSyncBookView& view);
  ~Epub() = default;
  bool load(bool buildIfMissing = true, bool skipLoadingCss = false);
#ifdef XP_APP_TEST
  bool loadMetadata(std::string& title, std::string& author);
#endif
  bool loadSyncMetadata(SyncMetadata& metadata);
  bool clearCache() const;
  void setupCacheDir() const;
  const std::string& getCachePath() const;
  const std::string& getPath() const;
  // Empty unless the encrypted-entry accessor failed to open.
  const std::string& getProtectionError() const;
  const std::string& getTitle() const;
  const std::string& getAuthor() const;
  const std::string& getLanguage() const;
  std::string getCoverBmpPath(bool cropped = false, bool originalThresholds = false) const;
  std::string getThumbBmpPath() const;
  std::string getThumbBmpPath(int height) const;
#ifndef ARDUINO
  // BookOracle compares the original native cover transactions.
  bool generateCoverBmp(bool cropped = false, bool originalThresholds = false) const;
  bool generateThumbBmp(int height, bool* outOfMemory = nullptr) const;
  // Locate the cover without building spine, TOC, or reading caches.
  bool generateThumbBmpFromSource(int height, bool* outOfMemory = nullptr);
#endif
  uint8_t* readItemContentsToBytes(const std::string& itemHref, size_t* size = nullptr,
                                   bool trailingNullByte = false) const;
  bool readItemContentsToStream(const std::string& itemHref, Print& out, size_t chunkSize, bool allowEarlyStop = false,
                                bool* outOfMemory = nullptr) const;
#ifndef ARDUINO
  bool extractItemToFile(const std::string& itemHref, const std::string& destPath, bool* outOfMemory = nullptr) const;
#endif
  bool getItemSize(const std::string& itemHref, size_t* size) const;
  BookMetadataCache::SpineEntry getSpineItem(int spineIndex) const;
  BookMetadataCache::TocEntry getTocItem(int tocIndex) const;
  int getSpineItemsCount() const;
  int getTocItemsCount() const;
  int getSpineIndexForTocIndex(int tocIndex) const;
  int getTocIndexForSpineIndex(int spineIndex) const;
  size_t getCumulativeSpineItemSize(int spineIndex) const;
  // First spine index whose cumulative size reaches `bytes`, or -1 past the end.
  int getSpineIndexForSize(size_t bytes) const;
  int getSpineIndexForTextReference() const;

  size_t getBookSize() const;
  float calculateProgress(int currentSpineIndex, float currentSpineRead) const;
  CssParser* getCssParser() const;
  int resolveHrefToSpineIndex(const std::string& href) const;
};
