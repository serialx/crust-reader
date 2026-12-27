// Frozen native operations for the host event fixtures.
constexpr const char* OUTBOX_NAME = "/events.jsonl";

using Subscriber = XpPluginSubscriber;
std::string outboxPath(const Subscriber& sub) { return std::string(sub.dir) + OUTBOX_NAME; }

namespace {
using MetadataDocument = std::string;
static_assert(sizeof(MetadataDocument) <= sizeof(XpPluginMetadataStorage));
static_assert(alignof(MetadataDocument) <= alignof(XpPluginMetadataStorage));

bool readMetadataDocument(const char* path, std::string& raw) {
  constexpr size_t MAX_BYTES = 2048;
  HalFile file;
  if (!Storage.openFileForRead("PHTP", path, file) || file.isDirectory()) return false;
  const size_t size = file.fileSize();
  if (size == 0 || size > MAX_BYTES) return false;
  if (heap_caps_get_largest_free_block(MALLOC_CAP_8BIT) < size + 512) {
    LOG_ERR("PHTP", "readFileToString OOM: %u bytes for %s", static_cast<unsigned>(size), path);
    return false;
  }
  raw.resize(size);
  if (file.read(raw.data(), size) != static_cast<int32_t>(size)) return false;
  file.close();
  return true;
}
}  // namespace

extern "C" bool xp_native_plugin_metadata(XpPluginMetadataStorage* storage, const char* path, XpPluginBuffer* bytes) {
  if (!path) {
    reinterpret_cast<MetadataDocument*>(storage)->~MetadataDocument();
    return false;
  }
  auto& value = *new (storage) MetadataDocument;
  if (!readMetadataDocument(path, value)) {
    value.~MetadataDocument();
    return false;
  }
  *bytes = {reinterpret_cast<uint8_t*>(value.data()), value.size()};
  return true;
}

namespace {
struct Context {
  String line;
};
struct AppendContext {
  const Subscriber& sub;
  const std::string path;
  const String& line;
  HalFile file;
};
static_assert(sizeof(Context) <= sizeof(XpPluginEventStorage));
static_assert(alignof(Context) <= alignof(XpPluginEventStorage));
static_assert(sizeof(AppendContext) <= sizeof(XpPluginAppendStorage));
static_assert(alignof(AppendContext) <= alignof(XpPluginAppendStorage));
static const XpPluginEmitOps emitCallbacks{
    nullptr,
    [](void*) {
      static const uint32_t nonce = esp_random();
      return nonce;
    },
    [](void*) { return static_cast<int64_t>(time(nullptr)); },
    [](void* p, XpPluginSpan bytes) {
      return static_cast<Context*>(p)->line.concat(reinterpret_cast<const char*>(bytes.data), bytes.len) != 0;
    },
    nullptr,
    [](void*, size_t size) { LOG_ERR("PEVT", "event line too large (%u); dropped", static_cast<unsigned>(size)); }};
}  // namespace

void eventAppend(XpPluginAppendStorage* storage, void* event, const Subscriber* sub, XpPluginOps* ops) {
  if (!ops) {
    reinterpret_cast<AppendContext*>(storage)->~AppendContext();
    return;
  }
  ops->ctx = new (storage) AppendContext{*sub, outboxPath(*sub), static_cast<Context*>(event)->line, {}};
  ops->call = [](void* p, uint32_t operation, uint64_t argument) -> uint64_t {
    auto& c = *static_cast<AppendContext*>(p);
    switch (static_cast<XpPluginAppendOp>(operation)) {
      case XP_PLUGIN_FILE_OPEN:
        c.file = Storage.open(c.path.c_str(), O_WRONLY | O_CREAT | O_APPEND);
        return c.file && c.file.isOpen();
      case XP_PLUGIN_FILE_CLOSE:
        c.file.close();
        break;
      case XP_PLUGIN_FILE_REMOVE:
        Storage.remove(c.path.c_str());
        break;
      case XP_PLUGIN_FILE_SIZE:
        return c.file.fileSize64();
      case XP_PLUGIN_FILE_WRITE:
        return c.file.write(reinterpret_cast<const uint8_t*>(c.line.c_str()), c.line.length());
      case XP_PLUGIN_FILE_TRUNCATE:
        c.file.truncate(argument);
        break;
      case XP_PLUGIN_FILE_FLUSH:
        c.file.flush();
        break;
      case XP_PLUGIN_FILE_OPEN_ERROR:
        LOG_ERR("PEVT", "%s: outbox open failed", c.sub.name);
        break;
      case XP_PLUGIN_FILE_CAP:
        LOG_DBG("PEVT", "%s: outbox over cap, dropped", c.sub.name);
        break;
      case XP_PLUGIN_FILE_SHORT:
        LOG_ERR("PEVT", "%s: short outbox append; event dropped", c.sub.name);
        break;
    }
    return 0;
  };
}

XpPluginSequence* eventCodec(XpPluginEventStorage* storage, XpPluginEmitOps* ops) {
  if (!ops) {
    reinterpret_cast<Context*>(storage)->~Context();
    return nullptr;
  }
  // A null sequence selects the shared Rust counter for reader and catalog events.
  auto& context = *new (storage) Context;
  *ops = emitCallbacks;
  ops->ctx = &context;
  return nullptr;
}
