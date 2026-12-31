#![allow(unsafe_code)]
use crate::app::abi;
#[cfg(feature = "app-test")]
use core::ffi::c_void;
use xp_ui::scene::Rect;
#[cfg(feature = "app-test")]
#[path = "../../../../../../test/qr_encode.rs"]
mod drawing_fixture;
use xp_ui::{
    model::Metrics,
    reader_chrome::{
        list,
        runtime::{ThemeFacts, ThemeMode},
    },
    scene::Error,
};

// Borrowed from the static EPUB leaf table.
// Every pointer is borrowed synchronously under the parent's resource guard.
#[repr(C)]
pub(crate) struct Physical {
    pub(super) list_theme: unsafe extern "C" fn(*mut list::Theme, *mut ThemeFacts, u8),
    #[cfg(feature = "app-test")]
    pub(in crate::app) header: unsafe extern "C" fn(Rect, abi::Text, u8),
    #[cfg(feature = "app-test")]
    pub(super) utility_footer: unsafe extern "C" fn(Rect, *const abi::Text),
    pub(super) qr: Option<unsafe extern "C" fn(abi::Text, u8, *mut u8, usize) -> bool>,
    #[cfg(feature = "app-test")]
    pub(super) toolbar_icon: unsafe extern "C" fn(u32, Rect, Rect),
    #[cfg(feature = "app-test")]
    pub(super) clear_fonts: unsafe extern "C" fn(),
    #[cfg(feature = "app-test")]
    pub(super) prewarm_rows: unsafe extern "C" fn(
        i32,
        *const c_void,
        unsafe extern "C" fn(*const c_void, u32) -> abi::Text,
        u32,
    ),
}

impl Physical {
    pub(super) unsafe fn clear_font_cache(&self, _owner: abi::FontOwner) {
        #[cfg(feature = "app-test")]
        (self.clear_fonts)();
        #[cfg(not(feature = "app-test"))]
        crate::font_runtime::release(_owner.get().cast(), 0);
    }
    // Keep theme facts off shared child dispatch and session render frames.
    #[inline(never)]
    pub(in crate::app) unsafe fn sample_theme(
        &self,
        services: &abi::Resources,
        theme: &mut list::Theme,
        mode: ThemeMode,
    ) -> Result<(), Error> {
        let mut facts = ThemeFacts::default();
        unsafe { (self.list_theme)(theme, &mut facts, u8::from(mode == ThemeMode::Toolbar)) };
        #[cfg(not(feature = "app-test"))]
        if mode == ThemeMode::Toolbar {
            theme.safe = super::super::geometry::toolbar_bounds(theme.screen, theme.safe);
        }
        facts.body_line_height = unsafe { services.line_height(theme.body_font) };
        facts.compose(theme, mode)
    }
}

pub(super) struct Fonts<'a>(pub(super) &'a abi::Resources);
impl Metrics for Fonts<'_> {
    fn width(&mut self, _: i32, _: &[u8], _: u8) -> i32 {
        // Utility views measure terminated resource labels through Texts.
        -1
    }
    fn line_height(&mut self, font: i32) -> i32 {
        unsafe { self.0.line_height(font) }
    }
}

const _: () = {
    let font_fields = if cfg!(feature = "app-test") { 1 } else { 0 };
    let pointer = core::mem::size_of::<unsafe extern "C" fn()>();
    assert!(core::mem::size_of::<Physical>() == (2 + 5 * font_fields) * pointer);
    assert!(core::mem::align_of::<Physical>() == core::mem::align_of::<unsafe extern "C" fn()>());
    assert!(core::mem::offset_of!(Physical, list_theme) == 0);
    #[cfg(feature = "app-test")]
    {
        assert!(core::mem::offset_of!(Physical, header) == pointer);
        assert!(core::mem::offset_of!(Physical, utility_footer) == 2 * pointer);
    }
    assert!(core::mem::offset_of!(Physical, qr) == (1 + 2 * font_fields) * pointer);
    #[cfg(feature = "app-test")]
    assert!(core::mem::offset_of!(Physical, toolbar_icon) == 4 * pointer);
    #[cfg(feature = "app-test")]
    assert!(core::mem::offset_of!(Physical, clear_fonts) == 5 * pointer);
    #[cfg(feature = "app-test")]
    assert!(core::mem::offset_of!(Physical, prewarm_rows) == (5 + font_fields) * pointer);
};
const _: fn(&Physical) = |p| {
    let _: unsafe extern "C" fn(*mut list::Theme, *mut ThemeFacts, u8) = p.list_theme;
    #[cfg(feature = "app-test")]
    let _: unsafe extern "C" fn(Rect, abi::Text, u8) = p.header;
    #[cfg(feature = "app-test")]
    let _: unsafe extern "C" fn(Rect, *const abi::Text) = p.utility_footer;
    let _: Option<unsafe extern "C" fn(abi::Text, u8, *mut u8, usize) -> bool> = p.qr;
    #[cfg(feature = "app-test")]
    let _: unsafe extern "C" fn(u32, Rect, Rect) = p.toolbar_icon;
    #[cfg(feature = "app-test")]
    let _: unsafe extern "C" fn() = p.clear_fonts;
    #[cfg(feature = "app-test")]
    let _: unsafe extern "C" fn(
        i32,
        *const c_void,
        unsafe extern "C" fn(*const c_void, u32) -> abi::Text,
        u32,
    ) = p.prewarm_rows;
};

#[cfg(not(feature = "app-test"))]
impl Physical {
    pub(super) fn delete_key(
        _leaves: &crate::app::epub::abi::XpEpubLeaves,
        command: &xp_ui::scene::Command,
        clip: Rect,
    ) {
        // SAFETY: The renderer lends the icon and clip for this command only.
        unsafe { super::icons::draw(3, command.rect, clip, command.paint) };
    }

    pub(super) fn qr_header(&self, _rect: Rect, _services: &abi::Resources) {
        #[cfg(not(feature = "band-only"))]
        {
            let title = _services.label(xp_core::i18n::ids::STR_DISPLAY_QR);
            // SAFETY: The terminated title stays live through the synchronous header draw.
            unsafe { crate::app::header::reader(_rect, title.wire(), false) };
        }
    }

    pub(super) fn qr_footer(
        &self,
        services: &abi::Resources,
        clip: Rect,
        back: crate::app::resources::Label<'_>,
    ) {
        let mut labels = [abi::Text::from_terminated(b"\0"); 4];
        labels[0] = back.wire();
        // SAFETY: The four labels outlive this clipped draw.
        unsafe { crate::app::hints::paint(services, &labels, Some(clip)) };
    }

    #[inline(always)]
    pub(super) fn grid<'a>(
        &self,
        services: &'static abi::Resources,
        payload: &[u8],
        version: u8,
        bitmap: Option<&'a mut crate::app::resources::Buffer>,
        bytes: usize,
    ) -> Option<&'a [u8]> {
        crate::app::qr::grid(services, payload, version, bitmap, bytes)
    }
}
