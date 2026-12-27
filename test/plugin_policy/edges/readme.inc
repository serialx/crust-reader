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
