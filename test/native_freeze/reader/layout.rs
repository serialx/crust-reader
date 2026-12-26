// SAFETY(unsafe_code): The host supplies aligned live layouts for each call and retains no pointers.
//! Device inputs of Trace.cpp. The synthetic scale, margins and theme differ
//! from production to catch a read of the wrong field, including on touch.
mod reader_layout;
mod theme_tokens;
mod fixture {
    pub use crate::theme::Theme;
    pub const SMALL: i32 = 21;
    pub const UI_10: i32 = 27;
    pub const UI_12: i32 = 31;
    #[repr(C)]
    struct Fonts {
        small: i32,
        body: i32,
    }
    unsafe extern "C" {
        safe fn trace_fonts() -> Fonts;
    }
    pub fn scale() -> (i32, i32) {
        let f = trace_fonts();
        (f.small, f.body)
    }
    use xp_ui::list;
    include!("style.rs");
}
mod theme {
    #[derive(Clone, Copy)]
    pub struct Theme(u8);
    impl Theme {
        pub fn installed(kind: u8) -> Self {
            Self(kind)
        }
        pub fn list_row_height(self) -> i16 {
            52
        }
        pub fn list_row_gap(self) -> i16 {
            // Only the installed kind has the fixture metrics.
            if self.0 == 3 {
                8
            } else {
                9
            }
        }
        pub fn list_inset(self) -> i16 {
            16
        }
        pub fn list_side_padding(self) -> i16 {
            22
        }
        pub fn list_scroll_width(self) -> i16 {
            3
        }
        pub fn list_row_radius(self) -> i16 {
            12
        }
        pub fn list_selection_style(self) -> i16 {
            2
        }
        pub fn list_scroll_side(self) -> i16 {
            1
        }
        pub fn list_title_bold(self) -> bool {
            true
        }
    }
}
use xp_ui::{dictionary::selection, home::file_view, koreader, xtc};
#[repr(C)]
pub struct BootMetrics {
    width: i16,
    height: i16,
    side: i16,
    top: i16,
    header: i16,
    spacing: i16,
}
#[no_mangle]
extern "C" fn trace_boot() -> BootMetrics {
    let l = reader_layout::boot();
    BootMetrics {
        width: l.screen.w,
        height: l.screen.h,
        side: l.side_padding,
        top: l.top_padding,
        header: l.header_height,
        spacing: l.spacing,
    }
}
#[no_mangle]
extern "C" fn selection_layout(out: &mut selection::Layout) {
    reader_layout::selection(out)
}
#[no_mangle]
extern "C" fn koLayout(out: Option<&mut koreader::Layout>, body: i32, sync: bool) {
    reader_layout::manual(out, body, sync)
}
#[no_mangle]
extern "C" fn filesLayout(out: &mut file_view::Layout, icons: &mut bool, extensions: &mut bool) {
    (*icons, *extensions) = reader_layout::files(out);
}
#[no_mangle]
extern "C" fn status(out: &mut reader_layout::Status) {
    *out = reader_layout::status()
}
#[no_mangle]
extern "C" fn trace_chapters(out: &mut xtc::Layout) {
    reader_layout::chapters(out)
}
