// The host encoder takes a table. Route its writes to the actual Rust line owner.
extern "C" {
void line(void*);
uint32_t nonce(void*);
int64_t clock_sample(void*);
bool concat(void*, XpPluginSpan);
void append(void*, const XpPluginSubscriber*, size_t);
void oversize(void*, size_t);
void transfer(const char*, XpPluginSpan, bool);
bool metadata(const char*);
bool remove_roots(const char*);
bool has(const char* path) { return Storage.exists(path); }
bool clear(const char* path) { return Storage.removeDir(path); }
void saved() { record("save"); }
void trace(const char* level, const char* tag, const char* format, ...) {
  printf("%s %s ", !strcmp(level, "ERR") ? "error" : "debug", tag);
  va_list args;
  va_start(args, format);
  vprintf(format, args);
  va_end(args);
}
struct EventRequest {
  XpPluginSubscriber* table;
  XpPluginSequence* seq;
  unsigned value;
  const XpPluginVar* vars;
};
void encode(void* request, void* line) {
  auto& e = *static_cast<EventRequest*>(request);
  XpPluginEmitOps ops{line, nonce, clock_sample, concat, append, oversize};
  xp_plugin_emit(e.table, e.seq, e.value, e.vars, 2, &ops);
}
// Adapt the scope of the fixture's old metadata ABI by moving the string.
static std::string* result;
void take_metadata(void* text) { new (result) std::string(std::move(*static_cast<std::string*>(text))); }
bool xp_native_plugin_metadata(XpPluginMetadataStorage* slot, const char* path, XpPluginBuffer* bytes) {
  result = reinterpret_cast<std::string*>(slot);
  if (!path) {
    std::destroy_at(result);
    record("release metadata");
    return false;
  }
  if (!metadata(path)) return false;
  *bytes = {reinterpret_cast<uint8_t*>(result->data()), result->size()};
  return true;
}
}
