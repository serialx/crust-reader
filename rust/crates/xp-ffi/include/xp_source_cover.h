#pragma once

#include <stddef.h>
#include <stdint.h>

// The codec borrows the open files until finish. Input, config and output
// point into the caller's fixed storage and stay valid only for this call.
struct XpCoverCodec {
  const void* input;
  const void* config;
  const void* output;
  uint8_t* scratch;
  size_t length;
  int32_t width, height;
  bool progressive;
};

struct XpSleepCover;
struct XpSourceCover {
  // Sleep passes an Epub directly. A null sleep argument means a Home BookReader.
  void (*init)(void* files, void* book, int32_t height, bool* oom, const XpSleepCover* sleep);
  void (*drop)(void*);
  uint8_t (*operation)(void*, uint32_t, uint32_t);
  void (*log)(void*, uint32_t, uint32_t);
  bool (*open_extract)(void*);
  size_t (*write)(void*, const uint8_t*, size_t);
  void (*log_gif)(void*, uint32_t);
  bool (*close_extract)(void*, bool flush);
  bool (*begin)(void*, void* storage, XpCoverCodec*, uint32_t kind, int32_t width, int32_t height, size_t scratch);
  void (*finish)(void* storage, uint32_t kind, bool success);
  size_t gif_limit;
  bool (*uses_bands)();
  // Borrow the terminated companion path only while opening the input and target.
  bool (*open_text)(void*, const uint8_t*);
  int32_t (*read_source)(void*, uint8_t*, size_t);
  size_t (*write_target)(void*, const uint8_t*, size_t);
};
extern "C" const XpSourceCover XP_SOURCE_COVER;

class HalFile;
class Print;
class Epub;

namespace sourcecover {
constexpr size_t CODEC_BYTES = 32 * sizeof(void*);
Epub& book(void*);
bool usesBands();
struct Target {
  int width, height;
  bool oneBit, crop, original;
};
bool jpeg(void*, XpCoverCodec&, HalFile&, Print&, const Target&, bool*);
void closeJpeg(void*, bool);
bool png(void*, XpCoverCodec&, HalFile&, Print&, const Target&, bool*, size_t);
void closePng(void*);
void gif(void*, XpCoverCodec&, HalFile&, Print&, const Target&, bool*);
void closeGif(void*, bool);
}  // namespace sourcecover
