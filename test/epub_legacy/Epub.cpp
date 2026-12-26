#include "Epub.h"

#include <BitmapHelpers.h>
#include <FsHelpers.h>
#include <GifImageLayout.h>
#ifdef ARDUINO
#include <HalDisplay.h>
#else
#include <GifLimitedWriter.h>
#endif
#include <GifToBmpConverter.h>
#include <HalStorage.h>
#include <JpegToBmpConverter.h>
#include <Logging.h>
#include <Memory.h>
#include <PngToBmpConverter.h>
#include <Txt.h>
#include <Utf8.h>
#include <ZipFile.h>
#include <freertos/FreeRTOS.h>
#include <freertos/semphr.h>
#include <xp_book.h>
#include <xp_source_cover.h>

#include <cassert>
#include <cstdlib>
#include <cstring>
#include <string_view>
#include <vector>

#include "Epub/parsers/PackageParser.h"

namespace {
std::string pathOnlyCachePath(const std::string& filepath, const std::string& cacheDir) {
  uint8_t key[XP_BOOK_CACHE_KEY_MAX]{};
  const auto length = xp_book_epub_key(std::hash<std::string>{}(filepath), key);
  return std::string(cacheDir).append(reinterpret_cast<const char*>(key), length);
}
}  // namespace

std::string Epub::makeCachePath(const std::string& filepath, const std::string& cacheDir,
                                const std::string& identitySourcePath, bool* identityRead) {
  uint64_t fileSize = 0;
  uint32_t modificationTime = 0;
  HalFile source = Storage.open(identitySourcePath.c_str());
  if (source) {
    fileSize = source.fileSize64();
    modificationTime = source.modificationTime();
  } else {
    LOG_ERR("EBP", "Could not open book to identify cache: %s", identitySourcePath.c_str());
  }
  if (identityRead) *identityRead = static_cast<bool>(source);

  return pathOnlyCachePath(filepath, cacheDir) + "_" + std::to_string(fileSize) + "_" +
         std::to_string(modificationTime);
}

std::string Epub::findCachePath(const std::string& filepath, const std::string& cacheDir, bool* identified) {
  bool identityRead = false;
  const std::string path = makeCachePath(filepath, cacheDir, filepath, &identityRead);
  if (identified) *identified = identityRead;
  const std::string legacy = pathOnlyCachePath(filepath, cacheDir);
  if (Storage.exists(path.c_str()) || !Storage.exists(legacy.c_str())) return path;
  // An unread book gives a "_0_0" key; keep the old cache until it can be read.
  if (!identityRead) return legacy;
  // Sections store image paths inside the old folder, so drop them before the
  // move. Rebuilt sections restore the position from the text offset in progress.bin.
  const std::string sections = legacy + "/sections";
  if (Storage.exists(sections.c_str()) && !Storage.removeDir(sections.c_str())) {
    LOG_ERR("EBP", "Failed to clear old sections: %s", sections.c_str());
    return legacy;
  }
  if (!Storage.rename(legacy.c_str(), path.c_str())) {
    LOG_ERR("EBP", "Failed to move cache %s -> %s", legacy.c_str(), path.c_str());
    return legacy;
  }
  LOG_INF("EBP", "Moved cache %s -> %s", legacy.c_str(), path.c_str());
  return path;
}

Epub::Epub(std::string filepath, const std::string& cacheDir) : filepath(std::move(filepath)) {
  cachePath = findCachePath(this->filepath, cacheDir);
}

namespace {
XpBookBorrow borrow(std::string_view text) { return {reinterpret_cast<const uint8_t*>(text.data()), text.size()}; }
std::string_view view(XpBookBorrow text) { return {reinterpret_cast<const char*>(text.data), text.len}; }
}  // namespace
Epub::BorrowedBook::BorrowedBook(void* context, const XpEpubBookView& view, const XpEpubBookBorrow& callbacks)
    : context(context),
      callbacks(callbacks),
      language(reinterpret_cast<const char*>(view.language.data), view.language.len),
      spineCount(view.spine_count),
      tocCount(view.toc_count),
      // Borrowers never load CSS. Keep the cache path only on the facade.
      css(std::string()) {}

Epub::Epub(void* book, const XpEpubBookView& view, const XpEpubBookBorrow& callbacks)
    : borrowedBook(std::in_place, book, view, callbacks),
      cachePath(reinterpret_cast<const char*>(view.cache_path.data), view.cache_path.len) {}

void Epub::borrowForSync(void* book, const XpSyncBookView& view) {
  assert(!borrowedBook && !bookMetadataCache);
  borrowedBook.emplace(book, view.view, *view.queries);
}

bool Epub::requireOwned() const {
  assert(!borrowedBook);
  return !borrowedBook;
}

const std::string& Epub::getProtectionError() const {
  if (!requireOwned()) return filepath;
  return protectionError;
}

CssParser* Epub::getCssParser() const { return borrowedBook ? nullptr : cssParser.get(); }

struct Epub::DocumentContext {
  Epub& epub;
  uint32_t kind;
  DocumentContext(Epub& epub, uint32_t kind) : epub(epub), kind(kind) {}
  BookMetadataCache::BookMetadata* metadata = nullptr;
  ZipFile* zip = nullptr;
  bool writeSpine = false, metadataOnly = false;
  std::string* containerResult = nullptr;
  std::string opfPath, navBase;
  size_t size = 0;
  std::optional<PackageParser> parser;
  struct Guide {
    std::string html, base, image;
  };
  std::optional<Guide> guide;
  const std::string& path() const {
    switch (kind) {
      case XP_PKG_NCX_PASS:
        return epub.tocNcxItem;
      case XP_PKG_NAV_PASS:
        return epub.tocNavItem;
      default:
        return opfPath;
    }
  }
};
XpBookDocumentServices Epub::documentServices(DocumentContext& context) {
  return {&context,
          [](void* opaque, uint32_t operation, size_t chunk) -> size_t {
            auto& ctx = *static_cast<DocumentContext*>(opaque);
            auto& epub = ctx.epub;
            switch (static_cast<XpBookDocumentOp>(operation)) {
              case XP_BOOK_DOCUMENT_FIND:
                return epub.findContentOpfFile(&ctx.opfPath, ctx.zip);
              case XP_BOOK_DOCUMENT_BASE:
                if (ctx.kind == XP_PKG_OPF_PASS)
                  epub.contentBasePath = ctx.opfPath.substr(0, ctx.opfPath.find_last_of('/') + 1);
                else if (ctx.kind == XP_PKG_NAV_PASS)
                  ctx.navBase = epub.tocNavItem.substr(0, epub.tocNavItem.find_last_of('/') + 1);
                return 1;
              case XP_BOOK_DOCUMENT_SIZE: {
                const char* path = ctx.kind == XP_PKG_CONTAINER ? "META-INF/container.xml" : ctx.path().c_str();
                return ctx.zip ? ctx.zip->getInflatedFileSize(path, &ctx.size) : epub.getItemSize(path, &ctx.size);
              }
              case XP_BOOK_DOCUMENT_SETUP: {
                std::string_view base, cachePath;
                BookMetadataCache* cache = nullptr;
                if (ctx.kind == XP_PKG_OPF_PASS) {
                  base = epub.contentBasePath;
                  cachePath = epub.cachePath;
                  cache = ctx.writeSpine ? epub.bookMetadataCache.get() : nullptr;
                } else if (ctx.kind != XP_PKG_CONTAINER) {
                  base = ctx.kind == XP_PKG_NAV_PASS ? ctx.navBase : epub.contentBasePath;
                  cache = epub.bookMetadataCache.get();
                }
                return ctx.parser.emplace(ctx.kind, base, ctx.size, cachePath, cache, ctx.metadataOnly).setup();
              }
              case XP_BOOK_DOCUMENT_READ: {
                const char* path = ctx.kind == XP_PKG_CONTAINER ? "META-INF/container.xml" : ctx.path().c_str();
                return ctx.zip ? ctx.zip->readFileToStream(path, *ctx.parser, chunk, ctx.metadataOnly)
                               : epub.readItemContentsToStream(path, *ctx.parser, chunk, ctx.metadataOnly);
              }
              case XP_BOOK_DOCUMENT_GUIDE_LOAD: {
                size_t size;
                uint8_t* bytes = epub.readItemContentsToBytes(ctx.parser->value(XP_PKG_GUIDE), &size, true);
                if (!bytes) return 0;
                auto& guide = ctx.guide.emplace();
                guide.html.assign(reinterpret_cast<char*>(bytes), size);
                free(bytes);
                const auto slash = ctx.parser->value(XP_PKG_GUIDE).rfind('/');
                if (slash != std::string::npos) guide.base = ctx.parser->value(XP_PKG_GUIDE).substr(0, slash + 1);
                return 1;
              }
              case XP_BOOK_DOCUMENT_GUIDE_ASSIGN:
                ctx.metadata->coverItemHref =
                    FsHelpers::normalisePath(FsHelpers::decodeUriEscapes(ctx.guide->base + ctx.guide->image));
                return 1;
              case XP_BOOK_DOCUMENT_GUIDE_RELEASE:
                ctx.guide.reset();
                return 1;
              case XP_BOOK_DOCUMENT_CSS: {
                auto css = ctx.parser->cssFiles();
                if (!css.empty()) epub.cssFiles = std::move(css);
                return 1;
              }
            }
            return 0;
          },
          [](void* opaque, uint32_t field) -> XpBookBorrow {
            auto& ctx = *static_cast<DocumentContext*>(opaque);
            if (field == XP_BOOK_DOCUMENT_AUXILIARY) return borrow(ctx.guide ? ctx.guide->html : ctx.path());
            return borrow(ctx.parser->view(field));
          },
          [](void* opaque, uint32_t field, XpBookBorrow value) {
            auto& ctx = *static_cast<DocumentContext*>(opaque);
            if (ctx.kind == XP_PKG_CONTAINER) {
              *ctx.containerResult = view(value);
              return;
            }
            if (field == XP_BOOK_DOCUMENT_AUXILIARY) {
              ctx.guide->image = view(value);
              return;
            }
            switch (field) {
              case XP_PKG_TITLE:
                ctx.metadata->title = utf8ComposeNfc(std::string(view(value)));
                break;
              case XP_PKG_AUTHOR:
                ctx.metadata->author = utf8ComposeNfc(std::string(view(value)));
                break;
              case XP_PKG_LANGUAGE:
                ctx.metadata->language = std::string(view(value));
                break;
              case XP_PKG_COVER:
                ctx.metadata->coverItemHref = std::string(view(value));
                break;
              case XP_PKG_TEXT:
                ctx.metadata->textReferenceHref = std::string(view(value));
                break;
              case XP_PKG_NCX:
                ctx.epub.tocNcxItem = std::string(view(value));
                break;
              case XP_PKG_NAV:
                ctx.epub.tocNavItem = std::string(view(value));
                break;
            }
          },
          [](void* opaque, uint32_t event) {
            [[maybe_unused]] auto& ctx = *static_cast<DocumentContext*>(opaque);
            switch (static_cast<XpBookDocumentDiagnostic>(event)) {
              case XP_BOOK_DOCUMENT_LOG_CONTAINER_SIZE:
                LOG_ERR("EBP", "Could not find or size META-INF/container.xml");
                break;
              case XP_BOOK_DOCUMENT_LOG_CONTAINER_READ:
                LOG_ERR("EBP", "Could not read META-INF/container.xml");
                break;
              case XP_BOOK_DOCUMENT_LOG_CONTAINER_ROOT:
                LOG_ERR("EBP", "Could not find valid rootfile in container.xml");
                break;
              case XP_BOOK_DOCUMENT_LOG_FIND_OPF:
                LOG_ERR("EBP", "Could not find content.opf in zip");
                break;
              case XP_BOOK_DOCUMENT_LOG_PARSING_OPF:
                LOG_DBG("EBP", "Parsing content.opf: %s", ctx.opfPath.c_str());
                break;
              case XP_BOOK_DOCUMENT_LOG_OPF_SIZE:
                LOG_ERR("EBP", "Could not get size of content.opf");
                break;
              case XP_BOOK_DOCUMENT_LOG_OPF_SETUP:
                LOG_ERR("EBP", "Could not setup content.opf parser");
                break;
              case XP_BOOK_DOCUMENT_LOG_OPF_READ:
                LOG_ERR("EBP", "Could not read content.opf");
                break;
              case XP_BOOK_DOCUMENT_LOG_METADATA_PARSED:
                LOG_DBG("EBP", "Successfully parsed package metadata");
                break;
              case XP_BOOK_DOCUMENT_LOG_GUIDE_FALLBACK:
                LOG_DBG("EBP", "No cover from metadata, trying guide cover page: %s",
                        ctx.parser->value(XP_PKG_GUIDE).c_str());
                break;
              case XP_BOOK_DOCUMENT_LOG_GUIDE_FOUND:
                LOG_DBG("EBP", "Found cover image from guide: %s", ctx.metadata->coverItemHref.c_str());
                break;
              case XP_BOOK_DOCUMENT_LOG_OPF_PARSED:
                LOG_DBG("EBP", "Successfully parsed content.opf");
                break;
              case XP_BOOK_DOCUMENT_LOG_NO_NCX:
                LOG_DBG("EBP", "No ncx file specified");
                break;
              case XP_BOOK_DOCUMENT_LOG_PARSING_NCX:
                LOG_DBG("EBP", "Parsing toc ncx file: %s", ctx.epub.tocNcxItem.c_str());
                break;
              case XP_BOOK_DOCUMENT_LOG_NCX_SIZE:
                LOG_ERR("EBP", "Could not get size of toc ncx file");
                break;
              case XP_BOOK_DOCUMENT_LOG_NCX_SETUP:
                LOG_ERR("EBP", "Could not setup toc ncx parser");
                break;
              case XP_BOOK_DOCUMENT_LOG_NCX_READ:
                LOG_ERR("EBP", "Could not read toc ncx file");
                break;
              case XP_BOOK_DOCUMENT_LOG_NO_NAV:
                LOG_DBG("EBP", "No nav file specified");
                break;
              case XP_BOOK_DOCUMENT_LOG_PARSING_NAV:
                LOG_DBG("EBP", "Parsing toc nav file: %s", ctx.epub.tocNavItem.c_str());
                break;
              case XP_BOOK_DOCUMENT_LOG_NAV_SIZE:
                LOG_ERR("EBP", "Could not get size of toc nav file");
                break;
              case XP_BOOK_DOCUMENT_LOG_NAV_SETUP:
                LOG_ERR("EBP", "Could not setup toc nav parser");
                break;
              case XP_BOOK_DOCUMENT_LOG_NAV_READ:
                LOG_ERR("EBP", "Could not read toc nav file");
                break;
              case XP_BOOK_DOCUMENT_LOG_NCX_PARSED:
                LOG_DBG("EBP", "Parsed TOC items");
                break;
              case XP_BOOK_DOCUMENT_LOG_NAV_PARSED:
                LOG_DBG("EBP", "Parsed TOC nav items");
                break;
            }
          }};
}
bool Epub::findContentOpfFile(std::string* result, ZipFile* zip) const {
  DocumentContext context{const_cast<Epub&>(*this), XP_PKG_CONTAINER};
  context.containerResult = result;
  context.zip = zip;
  const auto services = documentServices(context);
  return xp_book_document(&services, context.kind, false);
}
bool Epub::parseContentOpf(BookMetadataCache::BookMetadata& metadata, bool writeSpine, bool metadataOnly, ZipFile* zip,
                           bool* missingCover) {
  DocumentContext context{*this, XP_PKG_OPF_PASS};
  context.metadata = &metadata;
  context.zip = zip;
  context.writeSpine = writeSpine;
  context.metadataOnly = metadataOnly;
  const auto services = documentServices(context);
  if (!xp_book_document(&services, context.kind, metadataOnly)) return false;
  if (missingCover) {
    *missingCover = metadata.coverItemHref.empty() && context.parser && context.parser->value(XP_PKG_GUIDE).empty();
  }
  return true;
}
bool Epub::parseTocNcxFile() const {
  DocumentContext context{const_cast<Epub&>(*this), XP_PKG_NCX_PASS};
  const auto services = documentServices(context);
  return xp_book_document(&services, context.kind, false);
}
bool Epub::parseTocNavFile() const {
  DocumentContext context{const_cast<Epub&>(*this), XP_PKG_NAV_PASS};
  const auto services = documentServices(context);
  return xp_book_document(&services, context.kind, false);
}

void Epub::discoverCssFilesFromZip() {
  const std::string& opfDir = contentBasePath;
  ZipFile zf(filepath);

  if (!zf.enumerateFilePaths([&](std::string_view filePath) {
        if (!xp_book_discover_css(borrow(opfDir), borrow(filePath), cssFiles.size(), &cssFiles,
                                  [](void* opaque, size_t index) {
                                    return borrow((*static_cast<std::vector<std::string>*>(opaque))[index]);
                                  }))
          return;

        LOG_DBG("EBP", "Discovered CSS file via ZIP enumeration: %.*s", (int)filePath.size(), filePath.data());
        cssFiles.push_back(std::string{filePath});
      })) {
    LOG_ERR("EBP", "Failed to enumerate ZIP file paths for CSS discovery");
  }
}

CssParser::ParseResult Epub::parseCssFiles(const CssParser::CacheStatus status) const {
  struct Temp {
    std::string path;
    HalFile file;
  };
  struct Context {
    const Epub& epub;
    std::unique_ptr<XpBookCssEntry[]> entries;
    std::optional<Temp> temp;
  } context{*this, {}, {}};
  const XpBookCssParseServices services{
      &context,
      [](void* opaque, uint32_t operation, size_t index, size_t argument) -> size_t {
        auto& ctx = *static_cast<Context*>(opaque);
        const auto& epub = ctx.epub;
        const auto& paths = epub.cssFiles;
        switch (static_cast<XpBookCssOp>(operation)) {
          case XP_BOOK_CSS_FILE_CLEAR:
            epub.cssParser->clear();
            return 1;
          case XP_BOOK_CSS_FILE_DEDUP:
            ctx.entries = makeUniqueNoThrow<XpBookCssEntry[]>(argument);
            if (!ctx.entries) return 0;
            for (size_t i = 0; i < paths.size(); ++i) {
              ctx.entries[i].pathHash = ZipFile::fnvHash64(paths[i].data(), paths[i].size());
              ctx.entries[i].cssIndex = i;
            }
            std::sort(ctx.entries.get(), ctx.entries.get() + paths.size(),
                      [](const auto& a, const auto& b) { return a.pathHash < b.pathHash; });
            ZipFile(epub.filepath).enumerateFileEntries([&](std::string_view path, uint32_t crc, uint32_t size) {
              xp_book_css_observe(
                  ctx.entries.get(), paths.size(), {reinterpret_cast<const uint8_t*>(path.data()), path.size()}, crc,
                  size, const_cast<std::vector<std::string>*>(&paths), [](void* opaque, size_t i) -> XpBookSpan {
                    const auto& path = (*static_cast<const std::vector<std::string>*>(opaque))[i];
                    return {reinterpret_cast<const uint8_t*>(path.data()), path.size()};
                  });
            });
            std::sort(ctx.entries.get(), ctx.entries.get() + paths.size(),
                      [](const auto& a, const auto& b) { return a.cssIndex < b.cssIndex; });
            return reinterpret_cast<size_t>(ctx.entries.get());
          case XP_BOOK_CSS_FILE_HEAP:
            return ESP.getFreeHeap();
          case XP_BOOK_CSS_FILE_SIZE: {
            size_t size = 0;
            return epub.getItemSize(paths[index], &size) ? size : 0;
          }
          case XP_BOOK_CSS_FILE_OPEN_WRITE: {
            auto& temp = ctx.temp.emplace();
            temp.path = epub.getCachePath() + "/.tmp.css";
            return Storage.openFileForWrite("EBP", temp.path, temp.file);
          }
          case XP_BOOK_CSS_FILE_STREAM:
            return epub.readItemContentsToStream(paths[index], ctx.temp->file, argument);
          case XP_BOOK_CSS_FILE_CLOSE:
            ctx.temp->file.close();
            return 1;
          case XP_BOOK_CSS_FILE_REMOVE:
            Storage.remove(ctx.temp->path.c_str());
            return 1;
          case XP_BOOK_CSS_FILE_OPEN_READ:
            return Storage.openFileForRead("EBP", ctx.temp->path, ctx.temp->file);
          case XP_BOOK_CSS_FILE_PARSE:
            return static_cast<size_t>(epub.cssParser->loadFromStream(ctx.temp->file, paths[index]));
          case XP_BOOK_CSS_FILE_DROP_TEMP:
            ctx.temp.reset();
            return 1;
          case XP_BOOK_CSS_FILE_EMPTY:
            return epub.cssParser->empty();
          case XP_BOOK_CSS_FILE_SAVE:
            return epub.cssParser->saveToCache(argument != 0);
        }
        return 0;
      },
      [](void* opaque, uint32_t event, [[maybe_unused]] size_t index, [[maybe_unused]] size_t value) {
        [[maybe_unused]] const auto& epub = static_cast<Context*>(opaque)->epub;
        switch (static_cast<XpBookCssDiagnostic>(event)) {
          case XP_BOOK_CSS_LOG_NO_FILES:
            LOG_DBG("EBP", "No CSS files to parse, but CssParser created for inline styles");
            break;
          case XP_BOOK_CSS_LOG_COUNT:
            LOG_DBG("EBP", "CSS files to parse: %zu", value);
            break;
          case XP_BOOK_CSS_LOG_DEDUP_OOM:
            LOG_ERR("EBP", "Insufficient heap for CSS deduplication; parsing every stylesheet");
            break;
          case XP_BOOK_CSS_LOG_PARSING:
            LOG_DBG("EBP", "Parsing CSS file: %s", epub.cssFiles[index].c_str());
            break;
          case XP_BOOK_CSS_LOG_LOW_HEAP:
            LOG_ERR("EBP", "Insufficient heap for CSS parsing (%u bytes free, need %zu), skipping: %s",
                    static_cast<uint32_t>(value), size_t(65536), epub.cssFiles[index].c_str());
            break;
          case XP_BOOK_CSS_LOG_OVERSIZE:
            LOG_ERR("EBP", "CSS file too large (%zu bytes > %zu max), skipping: %s", value, size_t(131072),
                    epub.cssFiles[index].c_str());
            break;
          case XP_BOOK_CSS_LOG_CREATE:
            LOG_ERR("EBP", "Could not create temp CSS file");
            break;
          case XP_BOOK_CSS_LOG_READ:
            LOG_ERR("EBP", "Could not read CSS file: %s", epub.cssFiles[index].c_str());
            break;
          case XP_BOOK_CSS_LOG_OPEN:
            LOG_ERR("EBP", "Could not open temp CSS file for reading");
            break;
          case XP_BOOK_CSS_LOG_FAILED:
            LOG_ERR("EBP", "CSS parse failed; preserving any previous cache for a later retry");
            break;
          case XP_BOOK_CSS_LOG_EMPTY_PARTIAL:
            LOG_ERR("EBP", "CSS parsing stopped before any usable rules were loaded; cache will not be replaced");
            break;
          case XP_BOOK_CSS_LOG_KEEP_PARTIAL:
            LOG_DBG("EBP", "CSS retry remained partial; preserving the previous partial cache");
            break;
          case XP_BOOK_CSS_LOG_SAVE:
            LOG_ERR("EBP", "Failed to save CSS rules to cache");
            break;
          case XP_BOOK_CSS_LOG_LOADED:
            LOG_DBG("EBP", "Loaded %zu CSS style rules from %zu files (%zu identical duplicates skipped, %s)",
                    epub.cssParser->ruleCount(), epub.cssFiles.size(), index,
                    value == XP_BOOK_CSS_PARSE_COMPLETE ? "complete" : "partial");
            break;
        }
      }};
  return static_cast<CssParser::ParseResult>(
      xp_book_css_parse_files(&services, cssFiles.size(), status == CssParser::CacheStatus::Partial));
}

// load in the meta data for the epub file
// Opens the optional encrypted-entry accessor. A null result without an error
// means normal ZIP reads should be used. A hard error refuses the open with a
// user-presentable reason.
bool Epub::openProtection() {
  std::string err;
  decryptor = freeink::content::openProtectedBook(filepath, err);
  if (!err.empty()) {
    LOG_ERR("EBP", "protected content unavailable: %s", err.c_str());
    protectionError = err;
    return false;
  }
  if (decryptor) {
    LOG_DBG("EBP", "protected content; on-read access path open");
  }
  return true;
}

bool Epub::load(const bool buildIfMissing, const bool skipLoadingCss) {
  if (!requireOwned()) return false;
  struct Context {
    Epub& epub;
    std::optional<BookMetadataCache::BookMetadata> metadata;
  } context{*this, std::nullopt};
  static_assert(static_cast<uint8_t>(CssParser::CacheStatus::Complete) == 1 &&
                static_cast<uint8_t>(CssParser::CacheStatus::Partial) == 2 &&
                static_cast<uint8_t>(CssParser::CacheStatus::Invalid) == 3);
  static_assert(static_cast<uint8_t>(CssParser::CacheLoadResult::Complete) == 0 &&
                static_cast<uint8_t>(CssParser::CacheLoadResult::LowMemory) == 1 &&
                static_cast<uint8_t>(CssParser::CacheLoadResult::Invalid) == 2);
  static_assert(static_cast<uint8_t>(CssParser::ParseResult::Complete) == 0 &&
                static_cast<uint8_t>(CssParser::ParseResult::Partial) == 1 &&
                static_cast<uint8_t>(CssParser::ParseResult::Error) == 2);
  const XpBookServices services{
      &context,
      [](void* opaque, uint32_t operation, uint32_t argument) -> uint32_t {
        auto& context = *static_cast<Context*>(opaque);
        auto& epub = context.epub;
        switch (static_cast<XpBookOperation>(operation)) {
          case XP_BOOK_OPEN_PROTECTION:
            return epub.openProtection();
          case XP_BOOK_NEW_METADATA:
            epub.bookMetadataCache = makeUniqueNoThrow<BookMetadataCache>(epub.cachePath);
            return bool(epub.bookMetadataCache);
          case XP_BOOK_NEW_CSS:
            epub.cssParser = makeUniqueNoThrow<CssParser>(epub.cachePath);
            return bool(epub.cssParser);
          case XP_BOOK_LOAD_METADATA:
            return epub.bookMetadataCache->load();
          case XP_BOOK_IS_TEXT:
            return Txt::isTxtOrMd(epub.filepath);
          case XP_BOOK_VALIDATE_TEXT:
            return Txt::validateCache(epub.filepath, epub.cachePath, epub.bookMetadataCache->getCumulativeSize(0));
          case XP_BOOK_BUILD_TEXT:
            return Txt::buildTxtCache(epub.filepath, epub.cachePath, epub.bookMetadataCache);
          case XP_BOOK_CSS_INSPECT:
            return static_cast<uint32_t>(epub.cssParser->inspectCache());
          case XP_BOOK_CSS_LOAD:
            return static_cast<uint32_t>(epub.cssParser->loadFromCache());
          case XP_BOOK_CSS_DELETE:
            epub.cssParser->deleteCache();
            break;
          case XP_BOOK_COPY_METADATA:
            context.metadata.emplace(epub.bookMetadataCache->coreMetadata);
            break;
          case XP_BOOK_PARSE_OPF:
            if (!context.metadata) context.metadata.emplace();
            return epub.parseContentOpf(*context.metadata, argument != 0);
          case XP_BOOK_DISCOVER_CSS:
            epub.discoverCssFilesFromZip();
            break;
          case XP_BOOK_RELEASE_METADATA:
            epub.bookMetadataCache.reset();
            break;
          case XP_BOOK_PARSE_CSS:
            return static_cast<uint32_t>(epub.parseCssFiles(static_cast<CssParser::CacheStatus>(argument)));
          case XP_BOOK_REMOVE_SECTIONS:
            Storage.removeDir((epub.cachePath + "/sections").c_str());
            break;
          case XP_BOOK_CSS_CLEAR:
            epub.cssParser->clear();
            break;
          case XP_BOOK_SETUP_CACHE:
            epub.setupCacheDir();
            break;
          case XP_BOOK_BEGIN_WRITE:
            return epub.bookMetadataCache->beginWrite();
          case XP_BOOK_BEGIN_OPF:
            return epub.bookMetadataCache->beginContentOpfPass();
          case XP_BOOK_END_OPF:
            return epub.bookMetadataCache->endContentOpfPass();
          case XP_BOOK_BEGIN_TOC:
            return epub.bookMetadataCache->beginTocPass();
          case XP_BOOK_HAS_NAV:
            return !epub.tocNavItem.empty();
          case XP_BOOK_PARSE_NAV:
            return epub.parseTocNavFile();
          case XP_BOOK_HAS_NCX:
            return !epub.tocNcxItem.empty();
          case XP_BOOK_PARSE_NCX:
            return epub.parseTocNcxFile();
          case XP_BOOK_END_TOC:
            return epub.bookMetadataCache->endTocPass();
          case XP_BOOK_END_WRITE:
            return epub.bookMetadataCache->endWrite();
          case XP_BOOK_BUILD_BOOK:
            return epub.bookMetadataCache->buildBookBin(epub.filepath, *context.metadata);
          case XP_BOOK_CLEAN_TMP:
            return epub.bookMetadataCache->cleanupTmpFiles();
          case XP_BOOK_RELEASE_WORK_METADATA:
            context.metadata.reset();
            break;
        }
        return 0;
      },
      [](void*) -> uint32_t { return millis(); },
      [](void* opaque, uint32_t event, uint32_t elapsed) {
        auto& epub = static_cast<Context*>(opaque)->epub;
        switch (static_cast<XpBookDiagnostic>(event)) {
          case XP_BOOK_LOG_LOADING:
            LOG_DBG("EBP", "Loading ePub: %s", epub.filepath.c_str());
            break;
          case XP_BOOK_LOG_OOM_CACHE_CSS:
            LOG_ERR("EBP", "OOM: metadata cache or CSS parser");
            break;
          case XP_BOOK_LOG_TEXT_INVALID:
            LOG_DBG("EBP", "TXT/MD cache invalid or outdated: %s", epub.filepath.c_str());
            break;
          case XP_BOOK_LOG_OOM_TEXT_CACHE:
            LOG_ERR("EBP", "OOM: TXT/MD metadata cache");
            break;
          case XP_BOOK_LOG_TEXT_LOADED:
            LOG_DBG("EBP", "Loaded TXT/MD from cache: %s", epub.filepath.c_str());
            break;
          case XP_BOOK_LOG_CSS_LOW_MEMORY:
            LOG_ERR("EBP", "Insufficient heap to load CSS cache; keeping it for a later retry");
            break;
          case XP_BOOK_LOG_CSS_REBUILD:
            LOG_DBG("EBP", "CSS cache missing, partial, or invalid; attempting to parse source stylesheets");
            break;
          case XP_BOOK_LOG_CSS_OPF_FAILED:
            LOG_ERR("EBP", "Could not parse content.opf from cached bookMetadata for CSS files");
            break;
          case XP_BOOK_LOG_CSS_RELOAD_FAILED:
            LOG_ERR("EBP", "Failed to reload cache after CSS rebuild");
            break;
          case XP_BOOK_LOG_LOADED:
            LOG_DBG("EBP", "Loaded ePub: %s", epub.filepath.c_str());
            break;
          case XP_BOOK_LOG_BUILDING:
            LOG_DBG("EBP", "Cache not found, building spine/TOC cache");
            break;
          case XP_BOOK_LOG_BEGIN_WRITE_FAILED:
            LOG_ERR("EBP", "Could not begin writing cache");
            break;
          case XP_BOOK_LOG_BEGIN_OPF_FAILED:
            LOG_ERR("EBP", "Could not begin writing content.opf pass");
            break;
          case XP_BOOK_LOG_OPF_FAILED:
            LOG_ERR("EBP", "Could not parse content.opf");
            break;
          case XP_BOOK_LOG_END_OPF_FAILED:
            LOG_ERR("EBP", "Could not end writing content.opf pass");
            break;
          case XP_BOOK_LOG_OPF_TIME:
            LOG_DBG("EBP", "OPF pass completed in %lu ms", static_cast<unsigned long>(elapsed));
            break;
          case XP_BOOK_LOG_BEGIN_TOC_FAILED:
            LOG_ERR("EBP", "Could not begin writing toc pass");
            break;
          case XP_BOOK_LOG_NAV_ATTEMPT:
            LOG_DBG("EBP", "Attempting to parse EPUB 3 nav document");
            break;
          case XP_BOOK_LOG_NCX_FALLBACK:
            LOG_DBG("EBP", "Falling back to NCX TOC");
            break;
          case XP_BOOK_LOG_TOC_FAILED:
            LOG_ERR("EBP", "Warning: Could not parse any TOC format");
            break;
          case XP_BOOK_LOG_END_TOC_FAILED:
            LOG_ERR("EBP", "Could not end writing toc pass");
            break;
          case XP_BOOK_LOG_TOC_TIME:
            LOG_DBG("EBP", "TOC pass completed in %lu ms", static_cast<unsigned long>(elapsed));
            break;
          case XP_BOOK_LOG_END_WRITE_FAILED:
            LOG_ERR("EBP", "Could not end writing cache");
            break;
          case XP_BOOK_LOG_BUILD_FAILED:
            LOG_ERR("EBP", "Could not update mappings and sizes");
            break;
          case XP_BOOK_LOG_BUILD_TIME:
            LOG_DBG("EBP", "buildBookBin completed in %lu ms", static_cast<unsigned long>(elapsed));
            break;
          case XP_BOOK_LOG_TOTAL_TIME:
            LOG_DBG("EBP", "Total indexing completed in %lu ms", static_cast<unsigned long>(elapsed));
            break;
          case XP_BOOK_LOG_CLEAN_TMP_FAILED:
            LOG_DBG("EBP", "Could not cleanup tmp files - ignoring");
            break;
          case XP_BOOK_LOG_RELOAD_FAILED:
            LOG_ERR("EBP", "Failed to reload cache after writing");
            break;
        }
      }};
  return xp_book_load(&services, buildIfMissing, skipLoadingCss) != 0;
}

#ifdef XP_APP_TEST
// Native reference for the book and library differential tests.
bool Epub::loadMetadata(std::string& title, std::string& author) {
  if (!requireOwned()) return false;
  struct Context {
    Epub& epub;
    std::string& title;
    std::string& author;
    std::unique_ptr<BookMetadataCache> cache;
  } context{*this, title, author, {}};
  const XpBookMetadataServices services{
      &context,
      [](void* opaque, uint32_t operation) -> uint8_t {
        auto& ctx = *static_cast<Context*>(opaque);
        switch (static_cast<XpBookMetadataOperation>(operation)) {
          case XP_BOOK_META_CLEAR_OUTPUT:
            ctx.title.clear();
            ctx.author.clear();
            break;
          case XP_BOOK_META_IS_TEXT:
            return Txt::isTxtOrMd(ctx.epub.filepath);
          case XP_BOOK_META_TEXT_TITLE:
            ctx.title = utf8ComposeNfc(FsHelpers::getFileNameWithoutExtension(ctx.epub.filepath));
            break;
          case XP_BOOK_META_NEW_CACHE:
            ctx.cache = makeUniqueNoThrow<BookMetadataCache>(ctx.epub.cachePath);
            return bool(ctx.cache);
          case XP_BOOK_META_LOAD_CACHE:
            return ctx.cache->load();
          case XP_BOOK_META_COPY_CACHE:
            ctx.title = ctx.cache->coreMetadata.title;
            ctx.author = ctx.cache->coreMetadata.author;
            break;
          case XP_BOOK_META_DROP_CACHE:
            ctx.cache.reset();
            break;
          case XP_BOOK_META_LOAD_SOURCE:
            return ctx.epub.loadMetadataFromSource(ctx.title, ctx.author);
          default:
            return false;  // This adapter only supports metadata lookup operations.
        }
        return true;
      },
      [](void*, uint32_t) { LOG_ERR("EBP", "Could not allocate metadata cache reader"); }};
  return xp_book_metadata(&services) != 0;
}

bool Epub::loadMetadataFromSource(std::string& title, std::string& author) {
  struct Context {
    Epub& epub;
    std::string& title;
    std::string& author;
    ZipFile zip;
    BookMetadataCache::BookMetadata metadata;
  } context{*this, title, author, ZipFile(filepath), {}};
  static_assert(sizeof(void*) != 4 || sizeof(Context) <= 256);
  const XpBookMetadataServices services{&context,
                                        [](void* opaque, uint32_t operation) -> uint8_t {
                                          auto& ctx = *static_cast<Context*>(opaque);
                                          switch (static_cast<XpBookMetadataOperation>(operation)) {
                                            case XP_BOOK_META_OPEN_SOURCE:
                                              return ctx.zip.open();
                                            case XP_BOOK_META_PARSE_SOURCE:
                                              return ctx.epub.parseContentOpf(ctx.metadata, false, true, &ctx.zip);
                                            case XP_BOOK_META_CLOSE_SOURCE:
                                              ctx.zip.close();
                                              break;
                                            case XP_BOOK_META_COPY_SOURCE:
                                              ctx.title = std::move(ctx.metadata.title);
                                              ctx.author = std::move(ctx.metadata.author);
                                              break;
                                            default:
                                              return false;  // Source lookup has its own borrowed ZIP and metadata.
                                          }
                                          return true;
                                        },
                                        [](void* opaque, uint32_t) {
                                          const auto& ctx = *static_cast<Context*>(opaque);
                                          LOG_DBG("EBP", "Could not open ePub for package metadata: %s",
                                                  ctx.epub.filepath.c_str());
                                        }};
  return xp_book_metadata_source(&services) != 0;
}
#endif

bool Epub::loadSyncMetadata(SyncMetadata& metadata) {
  if (borrowedBook && filepath.empty()) return false;
  struct Context {
    Epub& epub;
    SyncMetadata& result;
    ZipFile zip;
    std::string path{};
    std::string base{};
    size_t size = 0;
    std::optional<PackageParser> parser{};
  } context{*this, metadata, ZipFile(filepath)};
  static_assert(sizeof(void*) != 4 || sizeof(Context) <= 256);
  const XpBookMetadataServices services{
      &context,
      [](void* opaque, uint32_t operation) -> uint8_t {
        auto& ctx = *static_cast<Context*>(opaque);
        switch (static_cast<XpBookMetadataOperation>(operation)) {
          case XP_BOOK_META_CLEAR_OUTPUT:
            ctx.result = {};
            break;
          case XP_BOOK_META_OPEN_SOURCE:
            return ctx.zip.open();
          case XP_BOOK_META_FIND_OPF:
            return ctx.epub.findContentOpfFile(&ctx.path, &ctx.zip);
          case XP_BOOK_META_SIZE_OPF:
            return ctx.zip.getInflatedFileSize(ctx.path.c_str(), &ctx.size);
          case XP_BOOK_META_SETUP_OPF:
            ctx.base = ctx.path.substr(0, ctx.path.find_last_of('/') + 1);
            ctx.parser.emplace(XP_PKG_OPF_PASS, ctx.base, ctx.size, ctx.epub.cachePath, nullptr, true);
            return ctx.parser->setup();
          case XP_BOOK_META_READ_OPF:
            return ctx.zip.readFileToStream(ctx.path.c_str(), *ctx.parser, 1024, true);
          case XP_BOOK_META_CLOSE_SOURCE:
            ctx.zip.close();
            break;
          case XP_BOOK_META_COPY_SYNC:
            ctx.result.isbn = ctx.parser->value(XP_PKG_ISBN);
            ctx.result.asin = ctx.parser->value(XP_PKG_ASIN);
            ctx.result.series = ctx.parser->value(XP_PKG_SERIES);
            ctx.result.seriesIndex = ctx.parser->seriesIndex();
            break;
          default:
            return false;  // Sync lookup does not use the metadata cache.
        }
        return true;
      },
      [](void* opaque, uint32_t) {
        const auto& ctx = *static_cast<Context*>(opaque);
        LOG_DBG("EBP", "Could not open ePub for sync metadata: %s", ctx.epub.filepath.c_str());
      }};
  return xp_book_sync_metadata(&services) != 0;
}

XpBookMetadataServices Epub::cacheServices() const {
  return {const_cast<Epub*>(this),
          [](void* opaque, uint32_t operation) -> uint8_t {
            const auto& epub = *static_cast<const Epub*>(opaque);
            switch (static_cast<XpBookMetadataOperation>(operation)) {
              case XP_BOOK_META_CACHE_EXISTS:
                return Storage.exists(epub.cachePath.c_str());
              case XP_BOOK_META_CACHE_REMOVE:
                return Storage.removeDir(epub.cachePath.c_str());
              case XP_BOOK_META_CACHE_MKDIR:
                return Storage.mkdir(epub.cachePath.c_str());
              default:
                return false;  // Directory operations share no parser/cache state.
            }
          },
          [](void*, uint32_t event) {
            switch (static_cast<XpBookMetadataDiagnostic>(event)) {
              case XP_BOOK_META_LOG_CACHE_ABSENT:
                LOG_DBG("EPB", "Cache does not exist, no action needed");
                break;
              case XP_BOOK_META_LOG_CACHE_CLEAR_FAILED:
                LOG_ERR("EPB", "Failed to clear cache");
                break;
              case XP_BOOK_META_LOG_CACHE_CLEARED:
                LOG_DBG("EPB", "Cache cleared successfully");
                break;
              default:
                break;  // Only directory diagnostics belong to this adapter.
            }
          }};
}

bool Epub::clearCache() const {
  if (!requireOwned()) return false;
  const auto services = cacheServices();
  return xp_book_clear_cache(&services) != 0;
}

void Epub::setupCacheDir() const {
  if (!requireOwned()) return;
  const auto services = cacheServices();
  xp_book_setup_cache(&services);
}

const std::string& Epub::getCachePath() const { return cachePath; }

const std::string& Epub::getPath() const {
  if (!requireOwned()) return filepath;
  return filepath;
}

const std::string& Epub::getTitle() const {
  if (!requireOwned()) return filepath;
  static std::string blank;
  if (!bookMetadataCache || !bookMetadataCache->isLoaded()) return blank;
  return bookMetadataCache->coreMetadata.title;
}

const std::string& Epub::getAuthor() const {
  if (!requireOwned()) return filepath;
  static std::string blank;
  if (!bookMetadataCache || !bookMetadataCache->isLoaded()) return blank;
  return bookMetadataCache->coreMetadata.author;
}

const std::string& Epub::getLanguage() const {
  if (borrowedBook) return borrowedBook->language;
  static std::string blank;
  if (!bookMetadataCache || !bookMetadataCache->isLoaded()) return blank;
  return bookMetadataCache->coreMetadata.language;
}

std::string Epub::getCoverBmpPath(bool cropped, bool originalThresholds) const {
  if (!requireOwned()) return {};
  std::string coverFileName = originalThresholds ? "cover_original" : "cover_legacy_v2";
  if (originalThresholds) coverFileName += panelGrayLevelsTag();
  if (cropped) coverFileName += "_crop";
  return cachePath + "/" + coverFileName + ".bmp";
}

namespace {
StaticSemaphore_t gifGenerationMutexStorage;
const SemaphoreHandle_t gifGenerationMutex = xSemaphoreCreateMutexStatic(&gifGenerationMutexStorage);

void gifExtractLog(const std::string& path, uint32_t event) {
  switch (static_cast<XpBookGifExtractDiagnostic>(event)) {
    case XP_BOOK_GIF_OPEN_FAILED:
      LOG_ERR("EBP", "Failed to create GIF extraction file: %s", path.c_str());
      break;
    case XP_BOOK_GIF_STREAM_FAILED:
      LOG_ERR("EBP", "GIF extraction failed, exceeded byte limit, or could not close: %s", path.c_str());
      break;
    case XP_BOOK_GIF_REMOVE_FAILED:
      LOG_ERR("EBP", "Failed to remove GIF temporary file: %s", path.c_str());
      break;
  }
}

#ifndef ARDUINO
bool extractGifCover(const Epub& epub, const std::string& href, const std::string& path, bool* outOfMemory) {
  HalFile file;
  struct Context {
    const Epub& epub;
    const std::string& href;
    const std::string& path;
    HalFile& file;
    bool* outOfMemory;
  } context{epub, href, path, file, outOfMemory};
  const XpBookGifExtractServices services{&context,
                                          [](void* opaque, uint32_t operation) -> uint8_t {
                                            auto& ctx = *static_cast<Context*>(opaque);
                                            switch (static_cast<XpBookGifExtractOperation>(operation)) {
                                              case XP_BOOK_GIF_OPEN:
                                                return Storage.openFileForWrite("EBP", ctx.path, ctx.file);
                                              case XP_BOOK_GIF_STREAM: {
                                                GifLimitedWriter limited(ctx.file, GifCommon::MAX_FILE_BYTES);
                                                return ctx.epub.readItemContentsToStream(ctx.href, limited, 1024, false,
                                                                                         ctx.outOfMemory);
                                              }
                                              case XP_BOOK_GIF_CLOSE:
                                                return ctx.file.close();
                                              case XP_BOOK_GIF_REMOVE:
                                                return Storage.remove(ctx.path.c_str());
                                              case XP_BOOK_GIF_EXISTS:
                                                return Storage.exists(ctx.path.c_str());
                                            }
                                            return 0;
                                          },
                                          [](void* opaque, uint32_t event) {
                                            auto& ctx = *static_cast<Context*>(opaque);
                                            gifExtractLog(ctx.path, event);
                                          }};
  return xp_book_gif_extract(&services) != 0;
}
#endif
}  // namespace

enum class BookCoverMode : uint32_t { Cover, CachedThumbnail, SourceThumbnail };
enum class BookImageKind : uint32_t { Unsupported, Jpeg, Png, Gif };

struct Epub::CoverContext {
  const Epub& epub;
  BookCoverMode mode;
  int height;
  bool cropped;
  bool original;
  bool* outOfMemory = nullptr;
#ifndef ARDUINO
  const std::string* href = nullptr;
  std::optional<std::string> ownedHref{};
#endif
  std::string sourcePath{};
  std::string gifTarget{};
  std::string gifOutput{};
  std::optional<HalFile> source{};
  std::optional<HalFile> output{};
#ifndef ARDUINO
  // BookOracle exercises the original native source transaction.
  std::unique_ptr<BookMetadataCache::BookMetadata> metadata{};
  std::unique_ptr<ZipFile> zip{};
#endif

  std::string target() const {
    return mode == BookCoverMode::Cover ? epub.getCoverBmpPath(cropped, original) : epub.getThumbBmpPath(height);
  }
};

struct SourceCoverFiles {
  using CoverContext = Epub::CoverContext;

  static uint8_t operation(void* opaque, uint32_t operation, uint32_t argument) {
    auto& ctx = *static_cast<CoverContext*>(opaque);
    const auto& epub = ctx.epub;
    switch (static_cast<XpBookCoverOperation>(operation)) {
      case XP_BOOK_COVER_TARGET_EXISTS:
        if (ctx.gifTarget.empty()) return Storage.exists(ctx.target().c_str());
        return Storage.exists(ctx.gifTarget.c_str());
      case XP_BOOK_COVER_MAKE_RASTER_SOURCE:
        ctx.sourcePath =
            epub.cachePath + (argument == static_cast<uint32_t>(BookImageKind::Jpeg) ? "/.cover.jpg" : "/.cover.png");
        break;
      case XP_BOOK_COVER_OPEN_SOURCE:
        ctx.source.emplace();
        return Storage.openFileForRead("EBP", ctx.sourcePath, *ctx.source);
      case XP_BOOK_COVER_OPEN_TARGET:
        ctx.output.emplace();
        if (ctx.gifOutput.empty()) return Storage.openFileForWrite("EBP", ctx.target(), *ctx.output);
        return Storage.openFileForWrite("EBP", ctx.gifOutput, *ctx.output);
      case XP_BOOK_COVER_CLOSE_SOURCE:
        return ctx.source->close();
      case XP_BOOK_COVER_CLOSE_TARGET:
        return ctx.output->close();
      case XP_BOOK_COVER_REMOVE_SOURCE:
        return Storage.remove(ctx.sourcePath.c_str());
      case XP_BOOK_COVER_REMOVE_TARGET:
        return Storage.remove(ctx.target().c_str());
      case XP_BOOK_COVER_CREATE_EMPTY: {
        HalFile file;
        const bool ok = Storage.openFileForWrite("EBP", ctx.target(), file);
        if (!ok && argument) LOG_ERR("EBP", "Could not cache missing thumbnail");
        return ok;
      }
      case XP_BOOK_COVER_PREPARE_GIF_TARGET:
        ctx.gifTarget = ctx.target();
        break;
      case XP_BOOK_COVER_LOCK:
        return gifGenerationMutex && xSemaphoreTake(gifGenerationMutex, portMAX_DELAY) == pdTRUE;
      case XP_BOOK_COVER_UNLOCK:
        xSemaphoreGive(gifGenerationMutex);
        break;
      case XP_BOOK_COVER_MAKE_GIF_PATHS:
        ctx.sourcePath = epub.cachePath + "/.cover.gif";
        ctx.gifOutput = ctx.gifTarget + ".tmp";
        break;
      case XP_BOOK_COVER_RENAME_TARGET:
        return Storage.rename(ctx.gifOutput.c_str(), ctx.gifTarget.c_str());
      case XP_BOOK_COVER_EXISTS_SOURCE:
        return Storage.exists(ctx.sourcePath.c_str());
      case XP_BOOK_COVER_EXISTS_TARGET_TEMP:
        return Storage.exists(ctx.gifOutput.c_str());
      case XP_BOOK_COVER_REMOVE_TARGET_TEMP:
        return Storage.remove(ctx.gifOutput.c_str());
      case XP_BOOK_COVER_RELEASE_GIF_HANDLES:
        ctx.output.reset();
        ctx.source.reset();
        std::string{}.swap(ctx.gifOutput);
        std::string{}.swap(ctx.sourcePath);
        break;
      default:
        return 0;
    }
    return 0;
  }

  static void log(void* opaque, uint32_t event, uint32_t value) {
    auto& ctx = *static_cast<CoverContext*>(opaque);
    switch (static_cast<XpBookCoverDiagnostic>(event)) {
      case XP_BOOK_COVER_LOG_CACHE_COVER:
        LOG_ERR("EBP", "Cannot generate cover BMP, cache not loaded");
        break;
      case XP_BOOK_COVER_LOG_EMPTY_COVER:
        LOG_ERR("EBP", "No known cover image");
        break;
      case XP_BOOK_COVER_LOG_JPEG_COVER_START:
        LOG_DBG("EBP", "Generating BMP from JPG cover image (%s mode%s)", ctx.cropped ? "cropped" : "fit",
                ctx.original ? ", original thresholds" : "");
        break;
      case XP_BOOK_COVER_LOG_PNG_COVER_START:
        LOG_DBG("EBP", "Generating BMP from PNG cover image (%s mode%s)", ctx.cropped ? "cropped" : "fit",
                ctx.original ? ", original thresholds" : "");
        break;
      case XP_BOOK_COVER_LOG_PNG_COVER_FAILED:
        LOG_ERR("EBP", "Failed to generate BMP from PNG cover image");
        break;
      case XP_BOOK_COVER_LOG_COVER_CONVERT_FAILED:
        LOG_ERR("EBP", "Failed to generate BMP from cover image");
        break;
      case XP_BOOK_COVER_LOG_JPEG_COVER_END:
        LOG_DBG("EBP", "Generated BMP from JPG cover image, success: %s", value ? "yes" : "no");
        break;
      case XP_BOOK_COVER_LOG_PNG_COVER_END:
        LOG_DBG("EBP", "Generated BMP from PNG cover image, success: %s", value ? "yes" : "no");
        break;
      case XP_BOOK_COVER_LOG_UNSUPPORTED_COVER:
        LOG_ERR("EBP", "Cover image is not a supported format, skipping");
        break;
      case XP_BOOK_COVER_LOG_CACHE_THUMB:
        LOG_ERR("EBP", "Cannot generate thumb BMP, cache not loaded");
        break;
      case XP_BOOK_COVER_LOG_OOM_SOURCE:
        LOG_ERR("EBP", "OOM: cover metadata");
        break;
      case XP_BOOK_COVER_LOG_OPEN_SOURCE_METADATA:
        LOG_ERR("EBP", "Could not open EPUB for cover metadata");
        break;
      case XP_BOOK_COVER_LOG_EMPTY_THUMB:
        LOG_DBG("EBP", "No known cover image for thumbnail");
        break;
      case XP_BOOK_COVER_LOG_JPEG_THUMB_START:
        LOG_DBG("EBP", "Generating thumb BMP from JPG cover image");
        break;
      case XP_BOOK_COVER_LOG_PNG_THUMB_START:
        LOG_DBG("EBP", "Generating thumb BMP from PNG cover image");
        break;
      case XP_BOOK_COVER_LOG_JPEG_THUMB_FAILED:
        LOG_ERR("EBP", "Failed to generate thumb BMP from JPG cover image");
        break;
      case XP_BOOK_COVER_LOG_PNG_THUMB_FAILED:
        LOG_ERR("EBP", "Failed to generate thumb BMP from PNG cover image");
        break;
      case XP_BOOK_COVER_LOG_JPEG_THUMB_END:
        LOG_DBG("EBP", "Generated thumb BMP from JPG cover image, success: %s", value ? "yes" : "no");
        break;
      case XP_BOOK_COVER_LOG_PNG_THUMB_END:
        LOG_DBG("EBP", "Generated thumb BMP from PNG cover image, success: %s", value ? "yes" : "no");
        break;
      case XP_BOOK_COVER_LOG_UNSUPPORTED_THUMB:
        LOG_ERR("EBP", "Cover image is not a supported format, skipping thumbnail");
        break;
      case XP_BOOK_COVER_LOG_GIF_LOCK:
        LOG_ERR("EBP", "Failed to lock GIF cache generation");
        break;
      case XP_BOOK_COVER_LOG_GIF_OPEN_SOURCE:
        LOG_ERR("EBP", "Failed to open extracted GIF: %s", ctx.sourcePath.c_str());
        break;
      case XP_BOOK_COVER_LOG_GIF_OPEN_TARGET:
        LOG_ERR("EBP", "Failed to create GIF BMP: %s", ctx.gifTarget.c_str());
        break;
      case XP_BOOK_COVER_LOG_GIF_RENAME:
        LOG_ERR("EBP", "Failed to publish GIF BMP: %s", ctx.gifTarget.c_str());
        break;
      case XP_BOOK_COVER_LOG_GIF_REMOVE_TEMP:
        LOG_ERR("EBP", "Failed to remove GIF temporary file: %s", (value ? ctx.gifOutput : ctx.sourcePath).c_str());
        break;
    }
  }

#ifdef ARDUINO
  static constexpr XpSourceCover leaves() {
    static_assert(sizeof(CoverContext) <= 64 * sizeof(void*) && alignof(CoverContext) <= alignof(uint64_t));
    return {[](void* files, void* object, int32_t height, bool* oom, const XpSleepCover* sleep) {
              if (sleep) {
                new (files)
                    CoverContext{*static_cast<Epub*>(object), BookCoverMode::Cover, 0, sleep->cropped, sleep->original};
                return;
              }
              new (files)
                  CoverContext{sourcecover::book(object), BookCoverMode::SourceThumbnail, height, false, false, oom};
            },
            [](void* files) { std::destroy_at(static_cast<CoverContext*>(files)); },
            operation,
            log,
            [](void* files) {
              auto& ctx = *static_cast<CoverContext*>(files);
              return Storage.openFileForWrite("EBP", ctx.sourcePath, ctx.source.emplace());
            },
            [](void* files, const uint8_t* bytes, size_t length) {
              return static_cast<CoverContext*>(files)->source->write(bytes, length);
            },
            [](void* files, uint32_t event) { gifExtractLog(static_cast<CoverContext*>(files)->sourcePath, event); },
            [](void* files, bool flush) {
              auto& source = static_cast<CoverContext*>(files)->source;
              if (flush) source->flush();
              const bool closed = source->close();
              if (flush) source.reset();
              return closed;
            },
            [](void* files, void* storage, XpCoverCodec* codec, uint32_t kind, int32_t width, int32_t height,
               size_t scratch) {
              auto& c = *static_cast<CoverContext*>(files);
              const sourcecover::Target target =
                  c.mode == BookCoverMode::Cover
                      ? sourcecover::Target{display.getDisplayHeight(), display.getDisplayWidth(), false, c.cropped,
                                            c.original}
                      : sourcecover::Target{width, height, true, kind != static_cast<uint32_t>(BookImageKind::Gif),
                                            false};
              switch (static_cast<BookImageKind>(kind)) {
                case BookImageKind::Jpeg:
                  return sourcecover::jpeg(storage, *codec, *c.source, *c.output, target, c.outOfMemory);
                case BookImageKind::Png:
                  return sourcecover::png(storage, *codec, *c.source, *c.output, target, c.outOfMemory, scratch);
                case BookImageKind::Gif:
                  sourcecover::gif(storage, *codec, *c.source, *c.output, target, c.outOfMemory);
                  return true;
                case BookImageKind::Unsupported:
                  break;
              }
              return false;
            },
            [](void* storage, uint32_t kind, bool success) {
              switch (static_cast<BookImageKind>(kind)) {
                case BookImageKind::Jpeg:
                  return sourcecover::closeJpeg(storage, success);
                case BookImageKind::Png:
                  return sourcecover::closePng(storage);
                case BookImageKind::Gif:
                  return sourcecover::closeGif(storage, success);
                case BookImageKind::Unsupported:
                  break;
              }
            },
            GifCommon::MAX_FILE_BYTES,
            sourcecover::usesBands,
            [](void* files, const uint8_t* path) {
              auto& ctx = *static_cast<CoverContext*>(files);
              return Storage.openFileForRead("TXT", reinterpret_cast<const char*>(path), ctx.source.emplace()) &&
                     Storage.openFileForWrite("TXT", ctx.target(), ctx.output.emplace());
            },
            [](void* files, uint8_t* bytes, size_t length) -> int32_t {
              return static_cast<CoverContext*>(files)->source->read(bytes, length);
            },
            [](void* files, const uint8_t* bytes, size_t length) {
              return static_cast<CoverContext*>(files)->output->write(bytes, length);
            }};
  }
#endif
};

#ifdef ARDUINO
const XpSourceCover XP_SOURCE_COVER = SourceCoverFiles::leaves();
#else
// The host BookOracle retains the native reference transaction.
bool Epub::generateBmp(CoverContext& context) const {
  static_assert(sizeof(void*) != 4 || sizeof(CoverContext) <= 256);
  const XpBookCoverServices services{
      &context,
      [](void* opaque, uint32_t operation, uint32_t argument) -> uint8_t {
        auto& ctx = *static_cast<CoverContext*>(opaque);
        const auto& epub = ctx.epub;
        switch (static_cast<XpBookCoverOperation>(operation)) {
          case XP_BOOK_COVER_CACHE_LOADED:
            return epub.bookMetadataCache && epub.bookMetadataCache->isLoaded();
          case XP_BOOK_COVER_COPY_COVER:
            ctx.ownedHref.emplace(epub.bookMetadataCache->coreMetadata.coverItemHref);
            ctx.href = &*ctx.ownedHref;
            break;
          case XP_BOOK_COVER_IS_TEXT:
            return Txt::isTxtOrMd(epub.filepath);
          case XP_BOOK_COVER_CONVERT_TEXT:
            return Txt::convertCoverImageToBmp(*ctx.href, ctx.target(),
                                               ctx.mode == BookCoverMode::Cover ? 0 : ctx.height, ctx.cropped,
                                               ctx.original, ctx.outOfMemory);
          case XP_BOOK_COVER_BORROW_COVER:
            ctx.href = &epub.bookMetadataCache->coreMetadata.coverItemHref;
            break;
          case XP_BOOK_COVER_COMPANION_COVER:
            ctx.ownedHref.emplace(Txt::findCompanionCoverImage(epub.filepath));
            ctx.href = &*ctx.ownedHref;
            break;
          case XP_BOOK_COVER_NEW_SOURCE:
            ctx.metadata = makeUniqueNoThrow<BookMetadataCache::BookMetadata>();
            ctx.zip = makeUniqueNoThrow<ZipFile>(epub.filepath);
            return ctx.metadata && ctx.zip;
          case XP_BOOK_COVER_SOURCE_ZIP_OPEN:
            return ctx.zip->open();
          case XP_BOOK_COVER_PARSE_SOURCE: {
            bool missing = false;
            if (!const_cast<Epub&>(epub).parseContentOpf(*ctx.metadata, false, false, ctx.zip.get(), &missing)) {
              return false;
            }
            if (!missing) return true;
            epub.setupCacheDir();
            HalFile marker;
            if (!Storage.openFileForWrite("EBP", ctx.target(), marker))
              LOG_ERR("EBP", "Could not cache missing thumbnail");
            return false;
          }
          case XP_BOOK_COVER_RELEASE_SOURCE_ZIP:
            ctx.zip.reset();
            break;
          case XP_BOOK_COVER_HAS_PROTECTION:
            return bool(epub.decryptor);
          case XP_BOOK_COVER_OPEN_PROTECTION:
            return const_cast<Epub&>(epub).openProtection();
          case XP_BOOK_COVER_SOURCE_COVER:
            ctx.href = &ctx.metadata->coverItemHref;
            break;
          case XP_BOOK_COVER_SETUP_CACHE:
            epub.setupCacheDir();
            break;
          case XP_BOOK_COVER_EXTRACT_RASTER:
            return epub.extractItemToFile(*ctx.href, ctx.sourcePath, ctx.outOfMemory);
          case XP_BOOK_COVER_EXTRACT_GIF:
            return extractGifCover(epub, *ctx.href, ctx.sourcePath, ctx.outOfMemory);
          default:
            return SourceCoverFiles::operation(opaque, operation, argument);
        }
        return 0;
      },
      [](void* opaque) -> XpBookSpan {
        const auto* href = static_cast<CoverContext*>(opaque)->href;
        return href ? XpBookSpan{reinterpret_cast<const uint8_t*>(href->data()), href->size()} : XpBookSpan{};
      },
      [](void* opaque, uint32_t kind, uint8_t thumb, int32_t width, int32_t height) -> uint8_t {
        auto& ctx = *static_cast<CoverContext*>(opaque);
        switch (static_cast<BookImageKind>(kind)) {
          case BookImageKind::Jpeg:
            return thumb ? JpegToBmpConverter::jpegFileTo1BitBmpStreamWithSize(*ctx.source, *ctx.output, width, height,
                                                                               ctx.outOfMemory)
                         : JpegToBmpConverter::jpegFileToBmpStream(*ctx.source, *ctx.output, ctx.cropped, ctx.original);
          case BookImageKind::Png:
            return thumb ? PngToBmpConverter::pngFileTo1BitBmpStreamWithSize(*ctx.source, *ctx.output, width, height,
                                                                             ctx.outOfMemory)
                         : PngToBmpConverter::pngFileToBmpStream(*ctx.source, *ctx.output, ctx.cropped, ctx.original);
          case BookImageKind::Gif:
            return thumb ? GifToBmpConverter::gifFileTo1BitBmpStreamWithSize(*ctx.source, *ctx.output, width, height,
                                                                             ctx.outOfMemory)
                         : GifToBmpConverter::gifFileToBmpStream(*ctx.source, *ctx.output, ctx.cropped, ctx.original);
          case BookImageKind::Unsupported:
            return false;
        }
        return false;
      },
      SourceCoverFiles::log};
  return xp_book_cover(&services, static_cast<uint32_t>(context.mode), context.height) != 0;
}

bool Epub::generateCoverBmp(bool cropped, bool originalThresholds) const {
  if (!requireOwned()) return false;
  CoverContext context{*this, BookCoverMode::Cover, 0, cropped, originalThresholds};
  return generateBmp(context);
}

#endif

std::string Epub::getThumbBmpPath() const {
  if (!requireOwned()) return {};
  return cachePath + "/thumb_[HEIGHT].bmp";
}
std::string Epub::getThumbBmpPath(int height) const {
  if (!requireOwned()) return {};
  return cachePath + "/thumb_" + std::to_string(height) + ".bmp";
}

#ifndef ARDUINO
bool Epub::generateThumbBmp(int height, bool* outOfMemory) const {
  if (!requireOwned()) return false;
  CoverContext context{*this, BookCoverMode::CachedThumbnail, height, false, false, outOfMemory};
  return generateBmp(context);
}

bool Epub::generateThumbBmpFromSource(int height, bool* outOfMemory) {
  if (!requireOwned()) return false;
  CoverContext context{*this, BookCoverMode::SourceThumbnail, height, false, false, outOfMemory};
  return generateBmp(context);
}

#endif

struct Epub::ItemContext {
  const Epub& epub;
  const std::string& href;
  std::string path;
  Print* output = nullptr;
  const std::string* destination = nullptr;
  HalFile* file = nullptr;
  bool* outOfMemory = nullptr;
};

XpBookIoServices Epub::itemServices(ItemContext& context) {
  return {&context,
          [](void* opaque, uint32_t operation) -> size_t {
            auto& ctx = *static_cast<ItemContext*>(opaque);
            switch (static_cast<XpBookIoControl>(operation)) {
              case XP_BOOK_IO_NORMALIZE:
                ctx.path = FsHelpers::normalisePath(ctx.href);
                break;
              case XP_BOOK_IO_IS_TEXT:
                return Txt::isTxtOrMd(ctx.epub.filepath);
              case XP_BOOK_IO_IS_ENCRYPTED:
                return ctx.epub.decryptor && ctx.epub.decryptor->isEncrypted(ctx.path);
              case XP_BOOK_IO_PLAIN_SIZE:
                return ctx.epub.decryptor->decryptedSize(ctx.path);
              case XP_BOOK_IO_OPEN_EXTRACT:
                return Storage.openFileForWrite("EBP", *ctx.destination, *ctx.file);
              case XP_BOOK_IO_FLUSH_EXTRACT:
                ctx.file->flush();
                break;
              case XP_BOOK_IO_CLOSE_EXTRACT:
                ctx.file->close();
                break;
              case XP_BOOK_IO_REMOVE_EXTRACT:
                Storage.remove(ctx.destination->c_str());
                break;
            }
            return 0;
          },
          [](void* opaque, size_t* size, uint8_t trailing) {
            auto& ctx = *static_cast<ItemContext*>(opaque);
            return ZipFile(ctx.epub.filepath).readFileToMemory(ctx.path.c_str(), size, trailing != 0);
          },
          [](void* opaque, uint32_t kind, size_t chunk, uint8_t early) -> uint8_t {
            auto& ctx = *static_cast<ItemContext*>(opaque);
            switch (static_cast<XpBookIoStream>(kind)) {
              case XP_BOOK_IO_TEXT:
                return Txt::streamTxtToHtml(ctx.epub.filepath, *ctx.output);
              case XP_BOOK_IO_ZIP:
                return ZipFile(ctx.epub.filepath)
                    .readFileToStream(ctx.path.c_str(), *ctx.output, chunk, early != 0, ctx.outOfMemory);
              case XP_BOOK_IO_RESOURCE:
                return ctx.epub.readItemContentsToStream(ctx.href, *ctx.output, chunk, early != 0, ctx.outOfMemory);
            }
            return 0;
          },
          [](void* opaque, XpBookSink append, void* sinkContext) -> uint8_t {
            auto& ctx = *static_cast<ItemContext*>(opaque);
            struct Sink {
              XpBookSink append;
              void* context;
            } sink{append, sinkContext};
            return ctx.epub.decryptor->decryptToSink(
                ctx.path,
                [](void* opaque, const uint8_t* data, size_t size) {
                  auto& sink = *static_cast<Sink*>(opaque);
                  return sink.append(sink.context, data, size) != 0;
                },
                &sink);
          },
          [](void* opaque, const uint8_t* data, size_t size) {
            return static_cast<ItemContext*>(opaque)->output->write(data, size);
          },
          [](void* opaque, uint8_t text, size_t* size) -> uint8_t {
            auto& ctx = *static_cast<ItemContext*>(opaque);
            if (!text) return ZipFile(ctx.epub.filepath).getInflatedFileSize(ctx.path.c_str(), size);
            HalFile file;
            if (!Storage.openFileForRead("EBP", ctx.epub.filepath, file)) return false;
            if (size) *size = file.size();
            return true;
          },
          [](size_t size) { return static_cast<uint8_t*>(malloc(size)); },
          [](uint8_t* bytes) { free(bytes); },
          [](void* opaque, uint32_t event, size_t total) {
            auto& ctx = *static_cast<ItemContext*>(opaque);
            switch (static_cast<XpBookIoDiagnostic>(event)) {
              case XP_BOOK_IO_EMPTY_HREF:
                LOG_DBG("EBP", "Failed to read item, empty href");
                break;
              case XP_BOOK_IO_MEMORY:
                LOG_ERR("EBP", "insufficient memory for %s (%u bytes)", ctx.path.c_str(), static_cast<unsigned>(total));
                break;
              case XP_BOOK_IO_READ_FAILED:
                LOG_ERR("EBP", "content read failed for %s", ctx.path.c_str());
                break;
              case XP_BOOK_IO_ZIP_READ_FAILED:
                LOG_DBG("EBP", "Failed to read item %s", ctx.path.c_str());
                break;
            }
          }};
}

uint8_t* Epub::readItemContentsToBytes(const std::string& itemHref, size_t* size, const bool trailingNullByte) const {
  if (!requireOwned()) return nullptr;
  ItemContext context{*this, itemHref, {}};
  const auto services = itemServices(context);
  return xp_book_read_bytes(&services, itemHref.empty(), size, trailingNullByte);
}

bool Epub::readItemContentsToStream(const std::string& itemHref, Print& out, const size_t chunkSize,
                                    const bool allowEarlyStop, bool* outOfMemory) const {
  if (borrowedBook) {
    if (chunkSize > UINT32_MAX) return false;
    const XpAppText href{reinterpret_cast<const uint8_t*>(itemHref.data()), itemHref.size()};
    return borrowedBook->callbacks.stream(
               borrowedBook->context, href, chunkSize, allowEarlyStop,
               [](void* context, const uint8_t* data, size_t size) -> uint8_t {
                 return static_cast<Print*>(context)->write(data, size) == size;
               },
               &out) != 0;
  }
  ItemContext context{*this, itemHref, {}, &out, nullptr, nullptr, outOfMemory};
  const auto services = itemServices(context);
  return xp_book_read_stream(&services, itemHref.empty(), chunkSize, allowEarlyStop) != 0;
}

#ifndef ARDUINO
bool Epub::extractItemToFile(const std::string& itemHref, const std::string& destPath, bool* outOfMemory) const {
  HalFile out;
  ItemContext context{*this, itemHref, {}, &out, &destPath, &out, outOfMemory};
  const auto services = itemServices(context);
  return xp_book_extract(&services) != 0;
}
#endif

bool Epub::getItemSize(const std::string& itemHref, size_t* size) const {
  if (borrowedBook) {
    uint32_t value = 0;
    const XpAppText href{reinterpret_cast<const uint8_t*>(itemHref.data()), itemHref.size()};
    if (!borrowedBook->callbacks.item_size(borrowedBook->context, href, &value)) return false;
    if (size) *size = value;
    return true;
  }
  ItemContext context{*this, itemHref, {}};
  const auto services = itemServices(context);
  return xp_book_item_size(&services, size) != 0;
}

int Epub::getSpineItemsCount() const {
  if (borrowedBook) return borrowedBook->spineCount;
  if (!bookMetadataCache || !bookMetadataCache->isLoaded()) {
    return 0;
  }
  return bookMetadataCache->getSpineCount();
}

size_t Epub::getCumulativeSpineItemSize(const int spineIndex) const {
  if (borrowedBook) return borrowedBook->callbacks.cumulative(borrowedBook->context, spineIndex);
  if (!bookMetadataCache || !bookMetadataCache->isLoaded()) {
    return 0;
  }
  return bookMetadataCache->getCumulativeSize(spineIndex);
}

BookMetadataCache::SpineEntry Epub::getSpineItem(const int spineIndex) const {
  if (borrowedBook) {
    BookMetadataCache::SpineEntry row;
    borrowedBook->callbacks.spine(
        borrowedBook->context, spineIndex,
        [](void* context, const XpEpubSpine* value) -> uint8_t {
          auto& row = *static_cast<BookMetadataCache::SpineEntry*>(context);
          row.href.assign(reinterpret_cast<const char*>(value->href.data), value->href.len);
          row.cumulativeSize = value->bytes;
          row.tocIndex = value->toc_index;
          return 1;
        },
        &row);
    return row;
  }
  const bool loaded = bookMetadataCache && bookMetadataCache->isLoaded();
  const auto plan = xp_book_lookup(loaded, spineIndex, loaded ? bookMetadataCache->getSpineCount() : 0, false);

  switch (static_cast<XpBookLookupDiagnostic>(plan.diagnostic)) {
    case XP_BOOK_LOOKUP_NONE:
    case XP_BOOK_LOOKUP_MISSING:
      break;
    case XP_BOOK_LOOKUP_UNLOADED:
      LOG_ERR("EBP", "getSpineItem called but cache not loaded");
      break;
    case XP_BOOK_LOOKUP_RANGE:
      LOG_ERR("EBP", "getSpineItem index:%d is out of range", spineIndex);
      break;
  }
  return plan.index < 0 ? BookMetadataCache::SpineEntry{} : bookMetadataCache->getSpineEntry(plan.index);
}

BookMetadataCache::TocEntry Epub::getTocItem(const int tocIndex) const {
  if (borrowedBook) {
    BookMetadataCache::TocEntry row;
    borrowedBook->callbacks.toc(
        borrowedBook->context, tocIndex,
        [](void* context, const XpEpubToc* value) -> uint8_t {
          auto& row = *static_cast<BookMetadataCache::TocEntry*>(context);
          row.title.assign(reinterpret_cast<const char*>(value->title.data), value->title.len);
          row.href.assign(reinterpret_cast<const char*>(value->href.data), value->href.len);
          row.anchor.assign(reinterpret_cast<const char*>(value->anchor.data), value->anchor.len);
          row.spineIndex = value->spine;
          row.level = value->level;
          return 1;
        },
        &row);
    return row;
  }
  const bool loaded = bookMetadataCache && bookMetadataCache->isLoaded();
  const auto plan = xp_book_lookup(loaded, tocIndex, loaded ? bookMetadataCache->getTocCount() : 0, true);

  switch (static_cast<XpBookLookupDiagnostic>(plan.diagnostic)) {
    case XP_BOOK_LOOKUP_NONE:
    case XP_BOOK_LOOKUP_MISSING:
      break;
    case XP_BOOK_LOOKUP_UNLOADED:
      LOG_DBG("EBP", "getTocItem called but cache not loaded");
      break;
    case XP_BOOK_LOOKUP_RANGE:
      LOG_DBG("EBP", "getTocItem index:%d is out of range", tocIndex);
      break;
  }
  return plan.index < 0 ? BookMetadataCache::TocEntry{} : bookMetadataCache->getTocEntry(plan.index);
}

int Epub::getTocItemsCount() const {
  if (borrowedBook) return borrowedBook->tocCount;
  if (!bookMetadataCache || !bookMetadataCache->isLoaded()) {
    return 0;
  }

  return bookMetadataCache->getTocCount();
}

// work out the section index for a toc index
int Epub::getSpineIndexForTocIndex(const int tocIndex) const {
  if (!requireOwned()) return 0;
  const bool loaded = bookMetadataCache && bookMetadataCache->isLoaded();
  auto plan = xp_book_lookup(loaded, tocIndex, loaded ? bookMetadataCache->getTocCount() : 0, true);

  switch (static_cast<XpBookLookupDiagnostic>(plan.diagnostic)) {
    case XP_BOOK_LOOKUP_NONE:
      break;
    case XP_BOOK_LOOKUP_UNLOADED:
      LOG_ERR("EBP", "getSpineIndexForTocIndex called but cache not loaded");
      break;
    case XP_BOOK_LOOKUP_RANGE:
      LOG_ERR("EBP", "getSpineIndexForTocIndex: tocIndex %d out of range", tocIndex);
      break;
    case XP_BOOK_LOOKUP_MISSING:
      break;
  }
  if (plan.index < 0) return 0;
  plan = xp_book_toc_spine(bookMetadataCache->getTocEntry(plan.index).spineIndex);
  if (static_cast<XpBookLookupDiagnostic>(plan.diagnostic) == XP_BOOK_LOOKUP_MISSING)
    LOG_DBG("EBP", "Section not found for TOC index %d", tocIndex);
  return plan.index;
}

int Epub::getTocIndexForSpineIndex(const int spineIndex) const { return getSpineItem(spineIndex).tocIndex; }

int Epub::getSpineIndexForSize(const size_t bytes) const {
  if (borrowedBook)
    return bytes > UINT32_MAX ? -1 : borrowedBook->callbacks.spine_for_size(borrowedBook->context, bytes);
  if (!bookMetadataCache || !bookMetadataCache->isLoaded() || static_cast<uint64_t>(bytes) > UINT32_MAX) return -1;
  return bookMetadataCache->getSpineIndexForSize(static_cast<uint32_t>(bytes));
}

size_t Epub::getBookSize() const {
  if (borrowedBook) return getSpineItemsCount() == 0 ? 0 : getCumulativeSpineItemSize(getSpineItemsCount() - 1);
  if (!bookMetadataCache || !bookMetadataCache->isLoaded() || bookMetadataCache->getSpineCount() == 0) {
    return 0;
  }
  return getCumulativeSpineItemSize(getSpineItemsCount() - 1);
}

int Epub::getSpineIndexForTextReference() const {
  if (!requireOwned()) return 0;
  if (!bookMetadataCache || !bookMetadataCache->isLoaded()) {
    LOG_ERR("EBP", "getSpineIndexForTextReference called but cache not loaded");
    return 0;
  }
  LOG_DBG("EBP", "Core Metadata: cover(%d)=%s, textReference(%d)=%s",
          bookMetadataCache->coreMetadata.coverItemHref.size(), bookMetadataCache->coreMetadata.coverItemHref.c_str(),
          bookMetadataCache->coreMetadata.textReferenceHref.size(),
          bookMetadataCache->coreMetadata.textReferenceHref.c_str());

  const int index = findSpine(bookMetadataCache->coreMetadata.textReferenceHref, false);
  if (index >= 0) {
    LOG_DBG("EBP", "Text reference %s found at index %d", bookMetadataCache->coreMetadata.textReferenceHref.c_str(),
            index);
    return index;
  }
  if (index == -1) LOG_DBG("EBP", "Section not found for text reference");
  return 0;
}

// Calculate progress in book (returns 0.0-1.0)
float Epub::calculateProgress(const int currentSpineIndex, const float currentSpineRead) const {
  const size_t bookSize = getBookSize();
  if (bookSize == 0) {
    return 0.0f;
  }
  const size_t prevChapterSize = (currentSpineIndex >= 1) ? getCumulativeSpineItemSize(currentSpineIndex - 1) : 0;
  return xp_book_progress(bookSize, prevChapterSize, getCumulativeSpineItemSize(currentSpineIndex), currentSpineRead);
}

int Epub::resolveHrefToSpineIndex(const std::string& href) const {
  if (!requireOwned()) return -1;
  if (!bookMetadataCache || !bookMetadataCache->isLoaded()) return -1;

  // Split before decoding so escaped '#' characters in filenames stay part of the path.
  const std::string rawTarget(view(xp_book_href_path(borrow(href))));
  const std::string target = FsHelpers::normalisePath(FsHelpers::decodeUriEscapes(rawTarget));

  return findSpine(target, true);
}

int Epub::findSpine(const std::string& target, bool filename) const {
  struct Context {
    const Epub& epub;
    std::optional<BookMetadataCache::SpineEntry> item;
  } context{*this, {}};
  return xp_book_find_spine(borrow(target), getSpineItemsCount(), filename, &context, [](void* opaque, size_t index) {
    auto& ctx = *static_cast<Context*>(opaque);
    ctx.item.reset();
    ctx.item.emplace(ctx.epub.getSpineItem(index));
    return borrow(ctx.item->href);
  });
}
