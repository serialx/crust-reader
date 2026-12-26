// d490e7a90, src/activities/browser/OpdsBrowserNative.cpp
    [](const uint8_t* bytes, size_t len, uint8_t* out, size_t capacity) -> size_t {
      if constexpr (sizeof(RELEASE_KEY) == 1) return 0;
      const String encoded = base64::encode(bytes, len);
      const size_t n = std::min<size_t>(encoded.length(), capacity);
      memcpy(out, encoded.c_str(), n);
      return n;
    };
