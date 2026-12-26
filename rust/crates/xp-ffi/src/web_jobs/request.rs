//! Static web request metadata. Neither lookup needs an active connection.
#![forbid(unsafe_code)]

use core::ffi::CStr;

// In the order of the generated spans in WebPages.cpp.
pub(crate) enum Page {
    Home,
    Files,
    Jszip,
    Css,
    Icons,
    Icon,
    EpubOptimizer,
    PluginHost,
    Plugins,
    Settings,
    Fonts,
    Runner,
}

impl Page {
    pub(crate) fn mime(&self) -> &'static CStr {
        use Page::*;
        match self {
            Home | Files | Plugins | Settings | Fonts | Runner => c"text/html",
            Jszip | EpubOptimizer | PluginHost => c"application/javascript",
            Css => c"text/css",
            Icons | Icon => c"image/svg+xml",
        }
    }
}

pub(crate) fn sync_field(key: &[u8]) -> Option<u32> {
    // Most web settings are ordinary table rows. Only these keys borrow
    // fields from the sync editor. Its field numbers are not contiguous.
    let suffix = key.strip_prefix(b"ko")?;
    const FIELDS: &[(&[u8], u32)] = &[
        (b"Username", 0),
        (b"Password", 1),
        (b"ServerUrl", 2),
        (b"ServerType", 3),
        (b"MatchMethod", 4),
        (b"SendMetadata", 5),
        (b"SyncClippings", 6),
        (b"SyncBehavior", 7),
        (b"Header1Name", 8),
        (b"Header1Value", 9),
        (b"Header2Name", 10),
        (b"Header2Value", 11),
        (b"SyncOnSleep", 14),
    ];
    FIELDS
        .iter()
        .find_map(|&(name, field)| (suffix == name).then_some(field))
}
