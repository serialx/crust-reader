#pragma once
#include "ImageToFramebufferDecoder.h"

class ImageDecoderFactory {
 public:
  // The selected decoder remains valid across later probes.
  static ImageToFramebufferDecoder* getDecoder(const std::string& imagePath);
  static bool isFormatSupported(const std::string& imagePath);
};
