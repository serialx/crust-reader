#include "JpegToFramebufferConverter.h"

#include <GfxRenderer.h>
#include <HalStorage.h>
#include <JPEGDEC.h>
#include <Logging.h>
#include <Memory.h>
#include <xp_book.h>
#include <xp_page_paint.h>

#include <algorithm>
#include <cstring>
#include <memory>
#include <new>

#include "ImagePipeline.h"

namespace {

// File I/O callbacks use pFile->fHandle to access the HalFile*,
// avoiding the need for global file state.
void* jpegOpen(const char* filename, int32_t* size) {
  // JPEGDEC releases this handle through jpegClose().
  HalFile* f = new (std::nothrow) HalFile();
  if (!f) {
    LOG_ERR("JPG", "OOM: JPEG file handle");
    return nullptr;
  }
  if (!Storage.openFileForRead("JPG", std::string(filename), *f)) {
    delete f;
    return nullptr;
  }
  *size = f->size();
  return f;
}

void jpegClose(void* handle) {
  HalFile* f = reinterpret_cast<HalFile*>(handle);
  if (f) {
    f->close();
    delete f;
  }
}

// JPEGDEC tracks file position via pFile->iPos internally (e.g. JPEGGetMoreData
// checks iPos < iSize to decide whether more data is available). The callbacks
// MUST maintain iPos to match the actual file position, otherwise progressive
// JPEGs with large headers fail during parsing.
int32_t jpegRead(JPEGFILE* pFile, uint8_t* pBuf, int32_t len) {
  HalFile* f = reinterpret_cast<HalFile*>(pFile->fHandle);
  if (!f) return 0;
  int32_t bytesRead = f->read(pBuf, len);
  if (bytesRead < 0) return 0;
  pFile->iPos += bytesRead;
  return bytesRead;
}

int32_t jpegSeek(JPEGFILE* pFile, int32_t pos) {
  HalFile* f = reinterpret_cast<HalFile*>(pFile->fHandle);
  if (!f) return -1;
  if (!f->seek(pos)) return -1;
  pFile->iPos = pos;
  return pos;
}

// The page decoder's input. JPEGDEC refills about 2 KB at unaligned offsets; serving those from
// whole-sector reads lets SdFat read straight into this buffer instead of its single data-cache
// sector. Without the buffer (allocation refused) reads go to the file as before.
constexpr size_t JPEG_READ_AHEAD = 8192;
struct PageJpegInput {
  HalFile file;
  uint8_t* ahead = nullptr;
  int32_t start = 0;   // file offset of ahead[0]
  int32_t filled = 0;  // valid bytes in ahead
};

void* pageJpegOpen(const char* filename, int32_t* size) {
  auto* in = new (std::nothrow) PageJpegInput();
  if (!in) {
    LOG_ERR("JPG", "OOM: JPEG file handle");
    return nullptr;
  }
  if (!Storage.openPageJpeg(filename, in->file)) {
    delete in;
    return nullptr;
  }
  in->ahead = static_cast<uint8_t*>(malloc(JPEG_READ_AHEAD));
  *size = in->file.size();
  return in;
}

void pageJpegClose(void* handle) {
  auto* in = static_cast<PageJpegInput*>(handle);
  if (!in) return;
  in->file.close();
  free(in->ahead);
  delete in;
}

int32_t pageJpegRead(JPEGFILE* pFile, uint8_t* pBuf, int32_t len) {
  auto* in = static_cast<PageJpegInput*>(pFile->fHandle);
  if (!in || len <= 0) return 0;
  if (!in->ahead) {
    if (in->file.position() != static_cast<size_t>(pFile->iPos) && !in->file.seek(pFile->iPos)) return 0;
    const int32_t n = in->file.read(pBuf, len);
    if (n <= 0) return 0;
    pFile->iPos += n;
    return n;
  }
  int32_t done = 0;
  while (done < len && pFile->iPos < pFile->iSize) {
    const int32_t pos = pFile->iPos;
    if (pos < in->start || pos >= in->start + in->filled) {
      const int32_t start = pos & ~511;
      if (in->file.position() != static_cast<size_t>(start) && !in->file.seek(start)) break;
      const int32_t n = in->file.read(in->ahead, JPEG_READ_AHEAD);
      in->start = start;
      in->filled = n > 0 ? n : 0;
      if (pos >= in->start + in->filled) break;
    }
    const int32_t count = std::min(len - done, in->start + in->filled - pos);
    memcpy(pBuf + done, in->ahead + (pos - in->start), count);
    done += count;
    pFile->iPos += count;
  }
  return done;
}

int32_t pageJpegSeek(JPEGFILE* pFile, int32_t pos) {
  auto* in = static_cast<PageJpegInput*>(pFile->fHandle);
  if (!in || pos < 0 || pos > pFile->iSize) return -1;
  if (!in->ahead && !in->file.seek(pos)) return -1;
  in->filled = 0;
  pFile->iPos = pos;
  return pos;
}

// JPEGDEC object is ~17 KB due to internal decode buffers.
// Heap-allocate on demand so memory is only used during active decode.
constexpr size_t JPEG_DECODER_APPROX_SIZE = 20 * 1024;
constexpr size_t MIN_FREE_HEAP_FOR_JPEG = JPEG_DECODER_APPROX_SIZE + 16 * 1024;

void logJpegDiagnostic(const char* path, int width, int height, int error, int result, uint32_t event,
                       uint32_t argument) {
  switch (static_cast<XpBookJpegEvent>(event)) {
    case XP_BOOK_JPEG_EVENT_HEAP:
      LOG_ERR("JPG", "Not enough heap for JPEG decoder (%u free, need %u)", argument, MIN_FREE_HEAP_FOR_JPEG);
      break;
    case XP_BOOK_JPEG_EVENT_DIMENSION_HEAP:
      LOG_ERR("JPG", "Not enough heap for JPEG decoder (%u free, need %u)", argument, MIN_FREE_HEAP_FOR_JPEG);
      break;
    case XP_BOOK_JPEG_EVENT_DIMENSION_ALLOCATION:
      LOG_ERR("JPG", "Failed to allocate JPEG decoder for dimensions");
      break;
    case XP_BOOK_JPEG_EVENT_DIMENSION_OPEN:
      LOG_ERR("JPG", "Failed to open JPEG for dimensions (err=%d): %s", error, path);
      break;
    case XP_BOOK_JPEG_EVENT_DIMENSIONS:
      LOG_DBG("JPG", "Image dimensions: %dx%d", width, height);
      break;
    case XP_BOOK_JPEG_EVENT_RENDER:
      LOG_DBG("JPG", "Decoding JPEG: %s", path);
      break;
    case XP_BOOK_JPEG_EVENT_ALLOCATION:
      LOG_ERR("JPG", "Failed to allocate JPEG decoder");
      break;
    case XP_BOOK_JPEG_EVENT_OPEN:
      LOG_ERR("JPG", "Failed to open JPEG (err=%d): %s", error, path);
      break;
    case XP_BOOK_JPEG_EVENT_PROGRESSIVE:
      LOG_INF("JPG", "Progressive JPEG detected - decoding DC coefficients only (lower quality)");
      break;
    case XP_BOOK_JPEG_EVENT_CACHE:
      LOG_ERR("JPG", "Failed to start cache stream, continuing without caching");
      break;
    case XP_BOOK_JPEG_EVENT_DECODE:
      LOG_ERR("JPG", "Decode failed (rc=%d, lastError=%d)", result, error);
      break;
    case XP_BOOK_JPEG_EVENT_TIME:
      break;
  }
}

extern "C" int32_t xp_page_image_jpeg_row(void*, const XpImageRow*);
int readerJpegDraw(JPEGDRAW* draw) {
  if (!draw->pUser) return 0;
  const XpImageRow row{draw->x,
                       draw->y,
                       draw->iWidthUsed,
                       draw->iHeight,
                       draw->iWidth,
                       reinterpret_cast<const uint8_t*>(draw->pPixels),
                       static_cast<size_t>(draw->iWidth) * draw->iHeight,
                       nullptr,
                       0,
                       0,
                       0,
                       8,
                       0};
  return xp_page_image_jpeg_row(draw->pUser, &row);
}

}  // namespace

extern "C" uint32_t xp_native_page_jpeg(XpPageJpeg* state, XpPageJpegOp operation, uint32_t argument) {
  auto* jpeg = static_cast<JPEGDEC*>(state->decoder);
  switch (operation) {
    case XP_PAGE_JPEG_ALLOCATE:
      state->decoder = new (std::nothrow) JPEGDEC();
      return state->decoder != nullptr;
    case XP_PAGE_JPEG_OPEN:
      // Viewer files use the original unbuffered stream. Only a resident
      // decode opens the handle separately to distinguish allocation failure.
      if (argument) {
        const auto* path = reinterpret_cast<const char*>(state->path);
        if (argument == 2) {
          auto file = makeUniqueNoThrow<HalFile>();
          if (!file) return 2;
          if (!Storage.openPageJpeg(path, *file)) return 3;
          const auto size = file->size();
          state->result = jpeg->open(file.release(), size, jpegClose, jpegRead, jpegSeek, readerJpegDraw);
        } else {
          state->result =
              jpeg->open(path, jpegOpen, jpegClose, jpegRead, jpegSeek, state->rows ? readerJpegDraw : nullptr);
        }
        state->error = jpeg->getLastError();
        return state->result == 1;
      }
      if (state->readback && state->readback->read) {
        const auto read = [](JPEGFILE* file, uint8_t* dest, int32_t count) -> int32_t {
          auto* source = static_cast<const XpImageReadback*>(file->fHandle);
          if (file->iPos < 0 || count <= 0) return 0;
          const auto n = source->read(source->context, file->iPos, dest, count);
          file->iPos += static_cast<int32_t>(n);
          return static_cast<int32_t>(n);
        };
        const auto seek = [](JPEGFILE* file, int32_t offset) -> int32_t {
          if (offset < 0 || offset > file->iSize) return -1;
          return file->iPos = offset;
        };
        state->result = jpeg->open(const_cast<XpImageReadback*>(state->readback), state->readback->size, nullptr, read,
                                   seek, readerJpegDraw);
        state->error = jpeg->getLastError();
        return state->result == 1;
      }
      state->result = jpeg->open(reinterpret_cast<const char*>(state->path), pageJpegOpen, pageJpegClose, pageJpegRead,
                                 pageJpegSeek, state->rows ? readerJpegDraw : nullptr);
      state->error = jpeg->getLastError();
      return state->result == 1;
    case XP_PAGE_JPEG_FACTS:
      state->width = jpeg->getWidth();
      state->height = jpeg->getHeight();
      state->progressive = jpeg->getJPEGType() == JPEG_MODE_PROGRESSIVE;
      break;
    case XP_PAGE_JPEG_CONFIGURE:
      jpeg->setPixelType(EIGHT_BIT_GRAYSCALE);
      jpeg->setUserPointer(state->rows);
      break;
    case XP_PAGE_JPEG_DECODE: {
      int scale = 0;
      switch (argument) {
        case 2:
          scale = JPEG_SCALE_HALF;
          break;
        case 4:
          scale = JPEG_SCALE_QUARTER;
          break;
        case 8:
          scale = JPEG_SCALE_EIGHTH;
          break;
        default:
          break;
      }
      state->result = jpeg->decode(0, 0, scale);
      state->error = jpeg->getLastError();
      return state->result == 1;
    }
    case XP_PAGE_JPEG_CLOSE:
      jpeg->close();
      break;
    case XP_PAGE_JPEG_FREE:
      delete jpeg;
      state->decoder = nullptr;
      break;
  }
  return 0;
}
extern "C" void xp_native_page_jpeg_log(const XpPageJpeg* state, uint32_t event, uint32_t argument) {
  if (event == XP_BOOK_JPEG_EVENT_TIME) {
    LOG_DBG("JPG", "JPEG decoding complete - render time: %lu ms", static_cast<unsigned long>(argument));
  } else if (event == XP_PAGE_JPEG_BAD_DIMENSIONS) {
    // Keep messages and limits aligned with ImageToFramebufferDecoder::validateAndStoreDimensions.
    // The formats stay inside loglite::supports(), see ImageDiagnostics.h.
    const auto width = static_cast<int>(state->width), height = static_cast<int>(state->height);
    if (argument == 1) {
      LOG_ERR("IMG", "Invalid %s dimensions: %dx%d", "JPEG", width, height);
    } else if (argument == 2) {
      LOG_ERR("IMG", "%s dimensions exceed supported limit: %dx%d (max %d per dimension)", "JPEG", width, height,
              32767);
    } else if (argument == 3) {
      // Both sides are at most 32767 here, so the product fits.
      LOG_ERR("IMG", "%s too large (%dx%d = %d pixels), max supported: %d pixels", "JPEG", width, height,
              width * height, 8388608);
    }
  } else {
    logJpegDiagnostic(reinterpret_cast<const char*>(state->path), state->width, state->height, state->error,
                      state->result, event, argument);
  }
}

bool JpegToFramebufferConverter::getDimensionsStatic(const std::string& path, ImageDimensions& out) {
  return xp_picture_dimensions(path.c_str(), path.size(), 1, &out.width, &out.height);
}

bool JpegToFramebufferConverter::decodeToFramebuffer(const std::string& path, GfxRenderer& renderer,
                                                     const RenderConfig& config) {
  bool written;
  return decodeToFramebuffer(path, renderer, config, written);
}

bool JpegToFramebufferConverter::decodeToFramebuffer(const std::string& path, GfxRenderer& renderer,
                                                     const RenderConfig& config, bool& written) {
  return renderPicture(path, renderer, config, 1, written);
}
