// The plugin ETag borrows the open guest file and leaves it at offset zero.
#include <HalStorage.h>
#include <xp_web_storage.h>

extern "C" bool xp_web_file_digest(XpSdFileSlot* slot, char* hex) {
  auto& file = *std::launder(reinterpret_cast<HalFile*>(slot));
  md5_context_t context;
  esp_rom_md5_init(&context);
  uint8_t data[128];
  int n;
  while ((n = file.read(data, sizeof(data))) > 0) {
    esp_rom_md5_update(&context, data, n);
  }
  if (n < 0 || !file.seekSet(0)) return false;
  uint8_t digest[16];
  esp_rom_md5_final(digest, &context);
  constexpr char digits[] = "0123456789abcdef";
  for (auto byte : digest) {
    *hex++ = digits[byte >> 4];
    *hex++ = digits[byte & 15];
  }
  *hex = 0;
  return true;
}
