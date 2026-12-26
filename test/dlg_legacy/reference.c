#include "qrcode.h"

unsigned reference(const uint8_t* text, unsigned length, uint8_t version, uint8_t* bitmap) {
  QRCode code;
  const QRCodeScratchSizes s = qrcode_getScratchSizes(version, ECC_LOW);
  uint8_t scratch[12000] = {0};
  const unsigned bytes = s.codewords + s.functionGrid + s.errorCorrection;
  if (bytes > sizeof(scratch)) return 0;
  if (qrcode_initBytes(&code, bitmap, version, ECC_LOW, (uint8_t*)text, length, scratch, scratch + s.codewords,
                       scratch + s.codewords + s.functionGrid))
    return 0;
  return bytes;
}
