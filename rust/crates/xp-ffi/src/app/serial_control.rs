//! Read-only diagnostics for the loop task. Reader position uses the existing
//! screenshot visitor under the same render lock.
use super::{app, dialog, ChildTarget, Target, TransitionKind};
use core::ffi::{c_char, c_void};

/// # Safety
/// The loop holds the render lock, provides two disjoint writable outputs and
/// uses the returned legacy object only until it releases that lock. Names
/// returned directly are static. Null with no object means no current target.
#[no_mangle]
pub unsafe extern "C" fn xp_app_control_state(
    legacy: *mut *const c_void,
    busy: *mut bool,
) -> *const c_char {
    *legacy = core::ptr::null();
    *busy = true;
    let Some(app) = app() else {
        return core::ptr::null();
    };
    let Some(target) = app.navigation.current() else {
        return core::ptr::null();
    };
    *busy = app.requested() || app.navigation.pending_kind() != TransitionKind::None;
    let name = match target {
        Target::Legacy(object) | Target::SettingsSection(object) => {
            *legacy = object.as_ptr();
            return core::ptr::null();
        }
        #[cfg(feature = "app-test")]
        Target::Session(_) => c"Session",
        #[cfg(not(feature = "app-test"))]
        Target::Session(s) if s.as_ref().facts().kind == super::abi::SETTINGS => c"Settings",
        #[cfg(not(feature = "app-test"))]
        Target::Session(_) => c"FileBrowser",
        Target::Home(_) => c"Home",
        Target::Settings(_) => c"Settings",
        Target::Keyboard(_) => c"KeyboardEntry",
        Target::NetworkModes(_) => c"NetworkModeSelection",
        Target::Wifi(_) => c"WifiSelection",
        #[cfg(not(feature = "app-test"))]
        Target::KoSettings(_) => c"KOReaderSettings",
        #[cfg(not(feature = "app-test"))]
        Target::ManualSync(owner) => owner.as_ref().control_name(),
        #[cfg(not(feature = "app-test"))]
        Target::TextSettings(_) => c"TextSettings",
        #[cfg(not(feature = "app-test"))]
        Target::Panel(_) => c"FrontlightPanel",
        #[cfg(not(feature = "app-test"))]
        Target::Startup(startup) => match startup.as_ref() {
            super::startup::Startup::Splash => c"Boot",
            super::startup::Startup::Crash(_) => c"Crash",
        },
        Target::Dialog(dialog) => match dialog {
            dialog::Target::Confirmation(_) => c"Confirmation",
            dialog::Target::Interval(_) => c"IntervalSelection",
            dialog::Target::Message(_) => c"FullScreenMessage",
        },
        Target::DefinitionClip(_) => c"ClipSelection",
        Target::Definition(_) => c"DictionaryDefinition",
        Target::Epub(reader) => {
            *busy |= reader.as_ref().control_busy();
            c"EpubReader"
        }
        #[cfg(not(feature = "app-test"))]
        Target::Xtc(_) => c"XtcReader",
        #[cfg(not(feature = "app-test"))]
        Target::XtcChapters(_) => c"XtcReaderChapterSelection",
        Target::ReaderChild { child, .. } => match child {
            ChildTarget::Menu(_) => c"EpubReaderMenu",
            ChildTarget::Chapters(_) => c"EpubReaderChapterSelection",
            ChildTarget::Bookmarks(_) => c"EpubReaderBookmarks",
            ChildTarget::Clippings(_) => c"EpubReaderClippings",
            ChildTarget::Percent(_) => c"EpubReaderPercentSelection",
            ChildTarget::Qr(_) => c"QrDisplay",
            ChildTarget::Footnote(_) => c"EpubReaderFootnotes",
            ChildTarget::Lookup(_) => c"DictionaryWordSelect",
            ChildTarget::Clip(_) => c"ClipSelection",
        },
    };
    name.as_ptr()
}
