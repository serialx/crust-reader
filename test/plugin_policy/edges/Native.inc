// Frozen at 04e687b6b. Only the exercises in Driver.cpp use these bindings.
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

std::string text(const XpPluginSpan span) { return {reinterpret_cast<const char*>(span.data), span.len}; }

// readFileToString's context, kept until the transfer is released.
struct Readme {
  std::string title, text;
  XpDefinitionNativeTransfer transfer;
  const char* path;
  HalFile file;
  size_t size;
  XpHalReadServices services;
};
static_assert(sizeof(Readme) <= sizeof(XpPluginReadmeStorage) && alignof(Readme) <= 8);
// A plain paged text view, not the book reader. Capped: a README is setup
// notes, not a book, and lives in RAM here.
constexpr size_t MAX_README_BYTES = 16 * 1024;
const XpPluginPhysical physical{
    .readme = [](XpPluginReadmeStorage* storage, const char* path, XpPluginSpan title) -> const void* {
      auto* const r = new (storage) Readme{text(title), {}, {}, path, {}, 0, {}};
      r->services = {r,
                     [](void* raw) {
                       auto& c = *static_cast<Readme*>(raw);
                       return Storage.openFileForRead("PCAT", c.path, c.file);
                     },
                     [](void* raw) { return static_cast<Readme*>(raw)->file.isDirectory(); },
                     [](void* raw) {
                       auto& c = *static_cast<Readme*>(raw);
                       c.size = c.file.fileSize();
                       return c.size;
                     },
                     [](void*) { return heap_caps_get_largest_free_block(MALLOC_CAP_8BIT); },
                     [](void* raw, size_t size) -> int32_t {
                       auto& c = *static_cast<Readme*>(raw);
                       c.text.resize(size);
                       return c.file.read(c.text.data(), size);
                     }};
      return &r->services;
    },
    .readme_done = [](XpPluginReadmeStorage* storage, uint32_t result) -> void* {
      auto& r = *reinterpret_cast<Readme*>(storage);
      if (r.file.isOpen()) r.file.close();
      if (result == 2) {
        LOG_ERR("PCAT", "readFileToString OOM: %u bytes for %s", static_cast<unsigned>(r.size), r.path);
      }
      if (result != 1) {
        LOG_ERR("PCAT", "README unreadable, empty, or over %u bytes: %s", static_cast<unsigned>(MAX_README_BYTES),
                r.path);
        return nullptr;
      }
      r.transfer.title = &r.title;
      r.transfer.text.move = &r.text;
      r.transfer.kind = XpDefinitionNativeTransfer::TextKind::Move;
      return &r.transfer;
    },
    .release_readme = [](XpPluginReadmeStorage* storage) { reinterpret_cast<Readme*>(storage)->~Readme(); },
};
bool xp_web_family_remove(const char* family, bool* save) {
  *save = false;
  if (!FontInstaller::isValidFamilyName(family)) return false;
  bool found = false;
  for (const auto* root : {FontInstallCatalog::FONTS_DIR_HIDDEN, FontInstallCatalog::FONTS_DIR_VISIBLE}) {
    char dir[160];
    snprintf(dir, sizeof(dir), "%s/%s", root, family);
    if (!Storage.exists(dir)) continue;
    if (!Storage.removeDir(dir)) {
      LOG_ERR("FONT", "Failed to remove family dir: %s", dir);
      return false;
    }
    found = true;
  }
  if (found && strcmp(SETTINGS.sdFontFamilyName, family) == 0) {
    SETTINGS.sdFontFamilyName[0] = 0;
    SETTINGS.fontPointSize = snapToNearestPointSize(BUILTIN_READER_POINT_SIZES, std::size(BUILTIN_READER_POINT_SIZES),
                                                    SETTINGS.fontPointSize);
    *save = true;
  }
  return true;
}
