// The services below the shipping publication and dialog page. The scripted world supplies them.
use crate::{
    app::{
        epub::{children::lookup_bands::Loan, option_popup::page},
        scene::list::{Replay, Use},
    },
    display_source::DisplaySource,
    glyph::GlyphTarget,
    Raw,
};
use core::ffi::c_void;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Text {
    pub data: *const u8,
    pub len: usize,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Labels {
    pub messages: [*const u8; 2],
    pub progress: [u8; 2],
}
#[repr(C)]
pub struct Source {
    pub owner: Raw,
    pub replay: Replay,
}
#[repr(C)]
pub struct BandGeometry {
    pub width: usize,
    pub height: usize,
    pub stride: usize,
    first: usize,
}
impl BandGeometry {
    pub fn current() -> Self {
        let mut out = core::mem::MaybeUninit::uninit();
        unsafe {
            p22_geometry(out.as_mut_ptr());
            out.assume_init()
        }
    }
    pub fn first(&self) -> usize {
        self.first
    }
    pub fn first_rows(&self) -> usize {
        (self.height - self.first).min(80)
    }
}

extern "C" {
    fn p22_geometry(out: *mut BandGeometry);
    fn p22_target(out: *mut GlyphTarget);
    fn p22_actions(
        root: *const Source,
        page: Replay,
        labels: &Labels,
        remember: unsafe extern "C" fn(Raw, &Labels) -> bool,
        visit: Use,
        context: Raw,
        out: Raw,
        repeat: bool,
    ) -> bool;
    #[link_name = "xp_dictionary_rows_band"]
    pub fn band(rows: Raw, first: i32, count: i32) -> *const u8;
    #[link_name = "xp_dictionary_rows_drop"]
    pub fn release(rows: Raw);
    #[link_name = "xp_dictionary_rows_prepare"]
    pub fn prepare(rows: Raw, first: Option<&Text>) -> bool;
    #[link_name = "xp_dictionary_rows_release_pixels"]
    pub fn release_pixels(rows: Raw);
    #[link_name = "p22_presentation"]
    pub fn presentation() -> *const Source;
    #[link_name = "p22_displayed"]
    pub fn displayed() -> *const Source;
    #[link_name = "p22_show"]
    pub fn publish(owner: Raw, replay: Replay);
    #[link_name = "p22_forget"]
    pub fn forget(owner: *const c_void);
    #[link_name = "p22_popup_geometry"]
    pub fn publish_geometry(popup: Raw);
    #[link_name = "p22_refresh"]
    pub fn refresh();
    #[link_name = "p22_inverted"]
    pub fn inverted() -> bool;
    #[link_name = "p22_source"]
    pub fn source(source: *mut DisplaySource) -> bool;
    #[link_name = "p22_abandon"]
    pub fn abandon();
    #[link_name = "p22_allocate"]
    pub fn allocate(bytes: usize) -> *mut u8;
    #[link_name = "p22_free"]
    pub fn free(data: *mut u8);
}

pub unsafe fn target() -> GlyphTarget {
    let mut out = core::mem::MaybeUninit::uninit();
    p22_target(out.as_mut_ptr());
    out.assume_init()
}
pub unsafe fn wrap(rows: Loan, popup: Raw, selection: i32, repeat: bool) -> Option<Loan> {
    page::wrap(rows, popup, selection, repeat)
}
/// The action layer of row 19 calls back through the one function that the owner gave it.
#[allow(clippy::too_many_arguments)]
pub unsafe fn actions(
    root: (Raw, Replay),
    page: Replay,
    labels: &Labels,
    remember: unsafe fn(Raw, &Labels) -> bool,
    visit: Use,
    context: Raw,
    out: Raw,
    repeat: bool,
) -> bool {
    static mut REMEMBER: Option<unsafe fn(Raw, &Labels) -> bool> = None;
    unsafe extern "C" fn call(raw: Raw, labels: &Labels) -> bool {
        REMEMBER.unwrap()(raw, labels)
    }
    REMEMBER = Some(remember);
    let root = Source {
        owner: root.0,
        replay: root.1,
    };
    p22_actions(&root, page, labels, call, visit, context, out, repeat)
}
