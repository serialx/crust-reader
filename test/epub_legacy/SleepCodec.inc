extern "C" Epub* xp_native_sleep_codec(const char* path, const char* cache) {
  return makeUniqueNoThrow<Epub>(Epub::ResolvedCache{}, path, cache).release();
}
extern "C" void xp_native_sleep_codec_drop(Epub* epub) { delete epub; }
