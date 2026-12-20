//! Read-only diagnostics for the loop task. Reader position uses the existing
//! screenshot visitor under the same render lock.
use super::{app, dialog, ChildTarget, Target, TransitionKind};
use core::ffi::c_char;

/// # Safety
/// The loop holds the render lock and supplies a writable busy flag.
/// Names are static. Null means no current target.
#[no_mangle]
pub unsafe extern "C" fn xp_app_control_state(busy: *mut bool) -> *const c_char {
    *busy = true;
    let Some(app) = app() else {
        return core::ptr::null();
    };
    let Some(target) = app.navigation.current() else {
        return core::ptr::null();
    };
    *busy = app.requested() || app.navigation.pending_kind() != TransitionKind::None;
    let name = match target {
        #[cfg(any(feature = "app-test", test))]
        Target::Legacy(_) | Target::SettingsSection(_) => return core::ptr::null(),
        #[cfg(not(feature = "app-test"))]
        Target::Sleep(_) => c"Sleep",
        #[cfg(feature = "app-test")]
        Target::Session(_) => c"Session",
        #[cfg(not(feature = "app-test"))]
        Target::Session(session) => session.as_ref().control_screen().name(),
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
