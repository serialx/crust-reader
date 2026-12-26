/**
 * Xtc.cpp
 *
 * Main XTC ebook class implementation
 * XTC ebook support for CrossPoint Reader
 */

#include "Xtc.h"

#include <Bitmap.h>
#include <HalStorage.h>
#include <Logging.h>
#include <freertos/FreeRTOS.h>
#include <freertos/task.h>
#include <xp_book.h>
#include <xp_xtc_image.h>

#include <cstring>
#include <optional>

#include "../Memory/Memory.h"

bool Xtc::load() {
  LOG_DBG("XTC", "Loading XTC: %s", filepath.c_str());

  // Initialize parser
  parser = makeUniqueNoThrow<xtc::XtcParser>();
  if (!parser) {
    LOG_ERR("XTC", "OOM: XtcParser");
    return false;
  }

  // Open XTC file
  xtc::XtcError err = parser->open(filepath.c_str());
  if (err != xtc::XtcError::OK) {
    LOG_ERR("XTC", "Failed to load: %s", xtc::errorToString(err));
    parser.reset();
    return false;
  }

  loaded = true;
  LOG_DBG("XTC", "Loaded XTC: %s (%lu pages)", filepath.c_str(), parser->getPageCount());
  return true;
}

bool Xtc::clearCache() const {
  const XpBookMetadataServices services{const_cast<Xtc*>(this),
                                        [](void* opaque, uint32_t operation) -> uint8_t {
                                          const auto& book = *static_cast<Xtc*>(opaque);
                                          switch (operation) {
                                            case XP_BOOK_META_CACHE_EXISTS:
                                              return Storage.exists(book.cachePath.c_str());
                                            case XP_BOOK_META_CACHE_REMOVE:
                                              return Storage.removeDir(book.cachePath.c_str());
                                          }
                                          return false;
                                        },
                                        [](void*, uint32_t event) {
                                          switch (event) {
                                            case XP_BOOK_META_LOG_CACHE_ABSENT:
                                              LOG_DBG("XTC", "Cache does not exist, no action needed");
                                              break;
                                            case XP_BOOK_META_LOG_CACHE_CLEAR_FAILED:
                                              LOG_ERR("XTC", "Failed to clear cache");
                                              break;
                                            case XP_BOOK_META_LOG_CACHE_CLEARED:
                                              LOG_DBG("XTC", "Cache cleared successfully");
                                              break;
                                          }
                                        }};
  return xp_book_clear_cache(&services);
}

namespace {
bool directory(void* opaque, uint32_t operation, XpBookBorrow path) {
  const auto* root = static_cast<const char*>(opaque);
  if (operation == XP_BOOK_DIRECTORY_EXISTS) return Storage.exists(root);
  if (path.len == std::strlen(root))
    Storage.mkdir(root);
  else
    Storage.mkdir(std::string(reinterpret_cast<const char*>(path.data), path.len).c_str());
  return true;
}
}  // namespace

void Xtc::setupCacheDir() const {
  xp_book_directories({reinterpret_cast<const uint8_t*>(cachePath.data()), cachePath.size()},
                      const_cast<char*>(cachePath.c_str()), directory);
}

std::string Xtc::getTitle() const {
  if (!loaded || !parser) {
    return "";
  }

  std::string title(parser->getTitle());
  const auto value = xp_book_xtc_title({reinterpret_cast<const uint8_t*>(filepath.data()), filepath.size()},
                                       {reinterpret_cast<const uint8_t*>(title.data()), title.size()});
  if (value.data == reinterpret_cast<const uint8_t*>(title.data())) return title;
  return {reinterpret_cast<const char*>(value.data), value.len};
}

std::string_view Xtc::residentTitle() const {
  if (!loaded || !parser) return {};
  const auto title = parser->getTitle();
  const auto value = xp_book_xtc_title({reinterpret_cast<const uint8_t*>(filepath.data()), filepath.size()},
                                       {reinterpret_cast<const uint8_t*>(title.data()), title.size()});
  return {reinterpret_cast<const char*>(value.data), value.len};
}

std::string Xtc::getAuthor() const {
  if (!loaded || !parser) {
    return "";
  }

  // Try to get author from XTC metadata
  return std::string(parser->getAuthor());
}

bool Xtc::hasChapters() const {
  if (!loaded || !parser) {
    return false;
  }
  return parser->hasChapters();
}

std::span<const XpXtcChapterRow> Xtc::getChapters() {
  // Preserve the native empty result's first-use lifetime registration.
  static const std::vector<xtc::ChapterInfo> kEmpty;
  if (!loaded || !parser) {
    return {};
  }
  return parser->getChapters();
}

std::string Xtc::getCoverBmpPath() const { return cachePath + xp_book_path(XpBookPath::Cover); }

bool Xtc::generateCoverBmp() const { return generateImage(false, 0); }
std::string Xtc::getThumbBmpPath() const { return cachePath + xp_book_path(XpBookPath::ThumbPattern); }
std::string Xtc::getThumbBmpPath(int height) const {
  return cachePath + xp_book_path(XpBookPath::ThumbPrefix) + std::to_string(height) + ".bmp";
}
bool Xtc::generateThumbBmp(int height, bool* outOfMemory) const { return generateImage(true, height, outOfMemory); }

namespace {
struct ImageFiles {
  const char* cache;
  bool thumb;
  int height;
  XpBookXtcThumbnail plan{};
  std::unique_ptr<uint8_t[]> scratch;
  struct CopyFiles {
    HalFile source, target;
  };
  std::optional<CopyFiles> copy;
  HalFile image;
  std::string cover() const { return std::string(cache) + "/cover.bmp"; }
  std::string path() const {
    return thumb ? std::string(cache) + "/thumb_" + std::to_string(height) + ".bmp" : cover();
  }
};
// Matches the inline storage in book_io/xtc.rs. The host fake has larger file objects.
static_assert(sizeof(ImageFiles) <= (sizeof(uintptr_t) == 4 ? 16 : 40) * sizeof(uintptr_t));
static_assert(alignof(ImageFiles) <= alignof(uintptr_t));
}  // namespace

extern "C" bool xp_xtc_image_exists(void* p) { return Storage.exists(static_cast<ImageFiles*>(p)->path().c_str()); }

extern "C" bool xp_xtc_image_open_source(void* p) {
  auto& files = *static_cast<ImageFiles*>(p);
  return Storage.openFileForRead("XTC", files.cover(), files.copy.emplace().source);
}

extern "C" bool xp_xtc_image_open_target(void* p) {
  auto& files = *static_cast<ImageFiles*>(p);
  return Storage.openFileForWrite("XTC", files.path(), files.copy->target);
}

extern "C" bool xp_xtc_image_open_output(void* p) {
  auto& files = *static_cast<ImageFiles*>(p);
  return Storage.openFileForWrite("XTC", files.path(), files.image);
}

const XpXtcImageLeaves xtcImageLeaves{
    [](void* p, const char* cache, bool thumb, int32_t height) {
      std::construct_at(static_cast<ImageFiles*>(p), cache, thumb, height);
    },
    [](void* p) { std::destroy_at(static_cast<ImageFiles*>(p)); },
    directory,
    [](void* p, size_t bytes, [[maybe_unused]] XpBookXtcInfo page, const XpBookXtcThumbnail* plan) {
      auto& ctx = *static_cast<ImageFiles*>(p);
      if (plan) {
        ctx.plan = *plan;
        LOG_DBG("XTC", "Generating thumb BMP: %dx%d -> %dx%d (scale: %.3f)", page.width, page.height, plan->width,
                plan->height, plan->scale);
      }
      ctx.scratch = makeUniqueNoThrow<uint8_t[]>(bytes);
      return ctx.scratch.get();
    },
    [](void* p) { return static_cast<ImageFiles*>(p)->copy->source.available() != 0; },
    [](void* p, uint8_t* bytes, size_t size) -> int32_t {
      return static_cast<ImageFiles*>(p)->copy->source.read(bytes, size);
    },
    [](void* p, const uint8_t* bytes, size_t size) {
      return static_cast<ImageFiles*>(p)->copy->target.write(bytes, size);
    },
    [](void* p, const uint8_t* bytes, size_t size) { return static_cast<ImageFiles*>(p)->image.write(bytes, size); },
    [](void*) { vTaskDelay(1); },
    [](void* opaque, uint32_t event, [[maybe_unused]] size_t bytes) {
      [[maybe_unused]] const auto& ctx = *static_cast<ImageFiles*>(opaque);
      switch (static_cast<XpBookXtcDiagnostic>(event)) {
        case XP_BOOK_XTC_LOG_COVER_UNLOADED:
          LOG_ERR("XTC", "Cannot generate cover BMP, file not loaded");
          break;
        case XP_BOOK_XTC_LOG_THUMB_UNLOADED:
          LOG_ERR("XTC", "Cannot generate thumb BMP, file not loaded");
          break;
        case XP_BOOK_XTC_LOG_NO_PAGES:
          LOG_ERR("XTC", "No pages in XTC file");
          break;
        case XP_BOOK_XTC_LOG_PAGE_INFO:
          LOG_DBG("XTC", "Failed to get first page info");
          break;
        case XP_BOOK_XTC_LOG_COPIED:
          LOG_DBG("XTC", "Copied cover to thumb (no scaling needed)");
          break;
        case XP_BOOK_XTC_LOG_COVER_OOM:
          LOG_ERR("XTC", "Failed to allocate cover buffers (%lu bytes)", static_cast<unsigned long>(bytes));
          break;
        case XP_BOOK_XTC_LOG_THUMB_OOM:
          LOG_ERR("XTC", "Failed to allocate thumb buffers (%lu bytes)", static_cast<unsigned long>(bytes));
          break;
        case XP_BOOK_XTC_LOG_COVER_READ:
          LOG_ERR("XTC", "Failed to load cover page");
          break;
        case XP_BOOK_XTC_LOG_THUMB_READ:
          LOG_ERR("XTC", "Failed to load cover page for thumb");
          break;
        case XP_BOOK_XTC_LOG_COVER_OPEN:
          LOG_DBG("XTC", "Failed to create cover BMP file");
          break;
        case XP_BOOK_XTC_LOG_THUMB_OPEN:
          LOG_DBG("XTC", "Failed to create thumb BMP file");
          break;
        case XP_BOOK_XTC_LOG_COVER_DONE:
          LOG_DBG("XTC", "Generated cover BMP: %s", ctx.path().c_str());
          break;
        case XP_BOOK_XTC_LOG_THUMB_DONE:
          LOG_DBG("XTC", "Generated thumb BMP (%dx%d): %s", ctx.plan.width, ctx.plan.height, ctx.path().c_str());
          break;
      }
    }};

bool Xtc::generateImage(bool thumb, int height, bool* outOfMemory) const {
  return xp_xtc_owner_generate(loaded && parser ? &parser->owner : nullptr, &xtcImageLeaves, cachePath.c_str(),
                               cachePath.size(), thumb, height, outOfMemory);
}

uint32_t Xtc::getPageCount() const {
  if (!loaded || !parser) {
    return 0;
  }
  return parser->getPageCount();
}

uint16_t Xtc::getPageWidth() const {
  if (!loaded || !parser) {
    return 0;
  }
  return parser->getWidth();
}

uint16_t Xtc::getPageHeight() const {
  if (!loaded || !parser) {
    return 0;
  }
  return parser->getHeight();
}

uint8_t Xtc::getBitDepth() const {
  if (!loaded || !parser) {
    return 1;  // Default to 1-bit
  }
  return parser->getBitDepth();
}

size_t Xtc::loadPage(uint32_t pageIndex, uint8_t* buffer, size_t bufferSize) const {
  if (!loaded || !parser) {
    return 0;
  }
  return const_cast<xtc::XtcParser*>(parser.get())->loadPage(pageIndex, buffer, bufferSize);
}

xtc::XtcError Xtc::loadPageStreaming(uint32_t pageIndex,
                                     std::function<void(const uint8_t* data, size_t size, size_t offset)> callback,
                                     size_t chunkSize) const {
  if (!loaded || !parser) {
    return xtc::XtcError::FILE_NOT_FOUND;
  }
  return const_cast<xtc::XtcParser*>(parser.get())->loadPageStreaming(pageIndex, callback, chunkSize);
}

uint8_t Xtc::calculateProgress(uint32_t currentPage) const {
  return xp_book_xtc_progress(loaded && bool(parser), currentPage, loaded && parser ? parser->getPageCount() : 0);
}

xtc::XtcError Xtc::getLastError() const {
  if (!parser) {
    return xtc::XtcError::FILE_NOT_FOUND;
  }
  return parser->getLastError();
}
