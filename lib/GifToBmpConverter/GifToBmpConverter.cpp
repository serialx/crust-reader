#include "GifToBmpConverter.h"

#include <GifCommon.h>
#include <HalDisplay.h>
#include <Logging.h>
#include <Print.h>
#include <xp_source_cover.h>

#include "../GfxRenderer/BitmapHelpers.h"

namespace {
struct ThumbnailInput : GifCommon::Source {
  bool outOfMemory = false;
  static void report(void* raw, uint32_t event, uint32_t a, uint32_t b, uint32_t c, uint32_t d) {
    auto& self = *static_cast<ThumbnailInput*>(static_cast<GifCommon::Source*>(raw));
    switch (event) {
      case XP_GIF_DIAG_BmpRows:
      case XP_GIF_DIAG_Scaling:
      case XP_GIF_DIAG_Atkinson1:
      case XP_GIF_DIAG_Atkinson2:
      case XP_GIF_DIAG_DecoderAlloc:
      case XP_GIF_DIAG_PipelineAlloc:
        self.outOfMemory = true;
        break;
    }
    GifCommon::Source::diagnostic(raw, event, a, b, c, d);
  }
};
struct Output {
  Print& stream;
  bool header = true;
};
bool writeBmp(void* context, const uint8_t* bytes, size_t len) {
  auto& self = *static_cast<Output*>(context);
  const size_t written = self.stream.write(bytes, len);
  if (!self.header && written != len)
    LOG_ERR("GIF", "Short BMP row write (%u of %u bytes)", static_cast<unsigned>(written), static_cast<unsigned>(len));
  self.header = false;
  return written == len;
}
struct GifLoan {
  ThumbnailInput source;
  Output stream;
  XpGifInput input;
  XpGifBmpConfig config;
  XpGifOutput sink;
  bool* oom;
};
static_assert(sizeof(GifLoan) <= sourcecover::CODEC_BYTES && alignof(GifLoan) <= alignof(uint64_t));

GifLoan* openGif(void* storage, HalFile& file, Print& output, int width, int height, bool oneBit, bool crop,
                 bool originalThresholds, bool* outOfMemory) {
  LOG_DBG("GIF", "Converting GIF to %s BMP (target: %dx%d)", oneBit ? "1-bit" : "2-bit", width, height);
  auto* loan =
      new (storage) GifLoan{{{file}},
                            {output},
                            {},
                            {width,
                             height,
                             oneBit,
                             crop,
                             originalThresholds,
                             {g_panelGrayLevels[0], g_panelGrayLevels[1], g_panelGrayLevels[2], g_panelGrayLevels[3]}},
                            {},
                            outOfMemory};
  loan->source.bmp = true;
  loan->input = loan->source.input();
  if (outOfMemory) loan->input.diagnostic = ThumbnailInput::report;
  loan->sink = {&loan->stream, writeBmp};
  return loan;
}
}  // namespace

void sourcecover::gif(void* storage, XpCoverCodec& codec, HalFile& file, Print& output, const Target& target,
                      bool* oom) {
  auto* loan =
      openGif(storage, file, output, target.width, target.height, target.oneBit, target.crop, target.original, oom);
  codec.input = &loan->input;
  codec.config = &loan->config;
  codec.output = &loan->sink;
}

void sourcecover::closeGif(void* storage, bool success) {
  auto& loan = *static_cast<GifLoan*>(storage);
  if (!success && loan.oom) *loan.oom = loan.source.outOfMemory;
  loan.~GifLoan();
}

bool GifToBmpConverter::gifFileToBmpStreamInternal(HalFile& file, Print& output, int width, int height, bool oneBit,
                                                   bool crop, bool originalThresholds, bool* outOfMemory) {
  alignas(GifLoan) uint8_t storage[sizeof(GifLoan)];
  auto* loan = openGif(storage, file, output, width, height, oneBit, crop, originalThresholds, outOfMemory);
  const bool ok = xp_gif_bmp(&loan->input, &loan->config, &loan->sink);
  sourcecover::closeGif(loan, ok);
  return ok;
}

bool GifToBmpConverter::gifFileToBmpStream(HalFile& file, Print& output, bool crop, bool originalThresholds) {
  return gifFileToBmpStreamInternal(file, output, display.getDisplayHeight(), display.getDisplayWidth(), false, crop,
                                    originalThresholds);
}

bool GifToBmpConverter::gifFileTo1BitBmpStreamWithSize(HalFile& file, Print& output, int width, int height,
                                                       bool* outOfMemory) {
  return gifFileToBmpStreamInternal(file, output, width, height, true, false, false, outOfMemory);
}
