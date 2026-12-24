//! The Rust side of lib/GfxRenderer/PresentationSource.h: the rows of a shown screen, the
//! callback that lends them, and the screen that the renderer remembers.
use core::ffi::c_void;

type Raw = *mut c_void;
pub(in crate::app) type Use = Option<unsafe extern "C" fn(Raw, *mut Rows)>;
pub(in crate::app) type Replay = unsafe extern "C" fn(Raw, Use, Raw, Raw, bool) -> bool;

/// PresentationRows.
#[repr(C)]
pub(in crate::app) struct Rows {
    pub(in crate::app) owner: Raw,
    pub(in crate::app) paint: unsafe extern "C" fn(Raw, *mut u8, i32, i32) -> bool,
    pub(in crate::app) popup: Option<unsafe extern "C" fn(Raw, *const c_void) -> bool>,
    pub(in crate::app) scratch: *mut u8,
}
/// DetachedRows::Operations.
#[repr(C)]
pub(in crate::app) struct Operations {
    pub(in crate::app) band: unsafe extern "C" fn(Raw, i32, i32) -> *const u8,
    pub(in crate::app) release: unsafe extern "C" fn(Raw),
    pub(in crate::app) prepare: Option<unsafe extern "C" fn(Raw) -> bool>,
    pub(in crate::app) release_pixels: Option<unsafe extern "C" fn(Raw)>,
    pub(in crate::app) scratch: Option<unsafe extern "C" fn(Raw) -> *mut u8>,
    #[cfg(feature = "display-uc8253")]
    pub(in crate::app) bytes: Option<unsafe extern "C" fn(Raw) -> usize>,
    pub(in crate::app) all_prepared: bool,
}
/// PresentationSource.
#[repr(C)]
pub(in crate::app) struct Source {
    pub(in crate::app) owner: Raw,
    pub(in crate::app) replay: Replay,
}
#[cfg(target_pointer_width = "32")]
const _: () = assert!(size_of::<Source>() == 8);

// The caller holds the render lock. SleepRows.cpp defines them, RustActivityAdapter.cpp the root.
extern "C" {
    /// Make `replay` with its owner the source of the screen.
    pub(in crate::app) fn xp_native_replay_publish(owner: Raw, replay: Replay);
    /// The source of the screen, or null.
    pub(in crate::app) fn xp_native_sleep_displayed() -> *const Source;
    /// The source below a popup layer, or the source of the screen. Null if there is none.
    pub(in crate::app) fn xp_native_recorded_source() -> *const Source;
}
