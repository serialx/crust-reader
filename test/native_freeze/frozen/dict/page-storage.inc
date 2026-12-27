    .reserve = [](void* pages, size_t limit) { return static_cast<HtmlPages*>(pages)->reserve(limit); },
    .append = [](void* pages, const XpPageInfo* info,
                 uint32_t visible) { return static_cast<HtmlPages*>(pages)->append(*info, visible); },
    .clear = [](void* pages) { static_cast<HtmlPages*>(pages)->clear(); },
