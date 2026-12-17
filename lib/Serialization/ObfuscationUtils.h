#pragma once

#include <Arduino.h>

#include <cstddef>
#include <cstdint>
#include <string>
#include <string_view>

/**
 * Credential obfuscation utilities using the ESP32's unique hardware MAC address.
 *
 * XOR-based obfuscation with the 6-byte eFuse MAC as key. Not cryptographically
 * secure, but prevents casual reading of credentials on the SD card and ties
 * obfuscated data to the specific device (cannot be decoded on another chip or PC).
 *
 */
namespace obfuscation {

// Stable six-byte eFuse MAC shared by the native and Rust store codecs.
const uint8_t* getHwKey();

// XOR obfuscate/deobfuscate in-place using hardware MAC key (symmetric operation)
void xorTransform(std::string& data);

// Obfuscate a plaintext string: XOR with hardware key, then base64-encode for JSON storage
String obfuscateToBase64(std::string_view plaintext);

// Decode base64 and de-obfuscate back to plaintext.
// Returns empty string on invalid base64 input; sets *ok to false if decode fails.
std::string deobfuscateFromBase64(const char* encoded, bool* ok = nullptr);

// Bounded variant. Rejects decoded output larger than maxDecodedLength before
// allocating its result buffer and reports that case through tooLong.
std::string deobfuscateFromBase64(const char* encoded, size_t maxDecodedLength, bool* ok, bool* tooLong);

}  // namespace obfuscation
