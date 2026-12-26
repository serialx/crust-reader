#include "Epub.h"

#include <BitmapHelpers.h>
#include <FsHelpers.h>
#include <GifImageLayout.h>
#include <GifToBmpConverter.h>
#include <HalDisplay.h>
#include <HalStorage.h>
#include <JpegToBmpConverter.h>
#include <Logging.h>
#include <Memory.h>
#include <PngToBmpConverter.h>
#include <ZipFile.h>
#include <freertos/FreeRTOS.h>
#include <freertos/semphr.h>
#include <xp_book.h>
#include <xp_source_cover.h>

#include <cassert>

namespace {
std::string cacheName(const std::string& filepath, const std::string& cacheDir, uint64_t size, uint32_t time,
                      bool legacy) {
  uint8_t key[XP_BOOK_IDENTIFIED_MAX]{};
  auto length = xp_book_cache_name(std::hash<std::string>{}(filepath), size, time, legacy, key);
  return std::string(cacheDir).append(reinterpret_cast<const char*>(key), length);
}
}  // namespace

extern "C" bool xp_native_epub_exists(const char* name) { return Storage.exists(name); }
extern "C" bool xp_native_epub_clear_sections(const char* legacy) {
  const std::string sections = std::string(legacy) + "/sections";
  if (!Storage.exists(sections.c_str()) || Storage.removeDir(sections.c_str())) return true;
  LOG_ERR("EBP", "Failed to clear old sections: %s", sections.c_str());
  return false;
}
extern "C" bool xp_native_epub_move(const char* legacy, const char* path) {
  if (!Storage.rename(legacy, path)) {
    LOG_ERR("EBP", "Failed to move cache %s -> %s", legacy, path);
    return false;
  }
  LOG_INF("EBP", "Moved cache %s -> %s", legacy, path);
  return true;
}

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

  return cacheName(filepath, cacheDir, fileSize, modificationTime, false);
}

std::string Epub::findCachePath(const std::string& filepath, const std::string& cacheDir, bool* identified) {
  bool identityRead = false;
  const std::string path = makeCachePath(filepath, cacheDir, filepath, &identityRead);
  if (identified) *identified = identityRead;

  const auto legacy = cacheName(filepath, cacheDir, 0, 0, true);
  if (xp_book_use_current(path.c_str(), legacy.c_str(), identityRead)) return path;
  return legacy;
}

Epub::Epub(std::string filepath, const std::string& cacheDir) : filepath(std::move(filepath)) {
  cachePath = findCachePath(this->filepath, cacheDir);
}

bool Epub::requireOwned() const {
  assert(!borrowedBook);
  return !borrowedBook;
}

const std::string& Epub::getCachePath() const { return cachePath; }

const std::string& Epub::getPath() const {
  if (!requireOwned()) return filepath;
  return filepath;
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

}  // namespace

enum class BookCoverMode : uint32_t { Cover, SourceThumbnail = 2 };
enum class BookImageKind : uint32_t { Unsupported, Jpeg, Png, Gif };

struct Epub::CoverContext {
  const Epub& epub;
  BookCoverMode mode;
  int height;
  bool cropped;
  bool original;
  bool* outOfMemory = nullptr;
  std::string sourcePath{};
  std::string gifTarget{};
  std::string gifOutput{};
  std::optional<HalFile> source{};
  std::optional<HalFile> output{};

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
};
const XpSourceCover XP_SOURCE_COVER = SourceCoverFiles::leaves();

std::string Epub::getThumbBmpPath() const {
  if (!requireOwned()) return {};
  return cachePath + "/thumb_[HEIGHT].bmp";
}
std::string Epub::getThumbBmpPath(int height) const {
  if (!requireOwned()) return {};
  return cachePath + "/thumb_" + std::to_string(height) + ".bmp";
}
