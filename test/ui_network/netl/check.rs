// SAFETY(unsafe_code): All C++ calls are synchronous with disjoint, live output layouts.
use xp_ui::{
    catalog::view::{self, Layout},
    network::wifi_view,
    scene::Rect,
};
include!("candidate.rs");
extern "C" {
    fn prepare(panel: i32, turn: i32, theme: i32, touch: i32, offset: i32, bezel: i32);
    fn expected(
        c: &mut Layout,
        w: &mut wifi_view::Layout,
        page: u8,
        notice: bool,
        line: i16,
        drop: i16,
    ) -> u8;
}
fn check(page: u8, notice: bool, line: i16, drop: i16, fault: &str) {
    let (mut old, mut old_wifi) = (Layout::default(), wifi_view::Layout::default());
    // SAFETY: The driver selects the device before calling either sample.
    let kind = unsafe { expected(&mut old, &mut old_wifi, page, notice, line, drop) };
    let (mut c, mut w) = (Layout::default(), wifi_view::Layout::default());
    let (mut actual, minimum, offset) = sample(&mut c, &mut w, page, notice, line);
    if fault == "rectangle" {
        std::mem::swap(&mut w.base.safe, &mut w.base.list.area);
    }
    if fault == "theme" {
        actual = 0;
    }
    content(&mut c, actual, page);
    let hit = search_button(
        &c,
        actual,
        drop,
        minimum,
        offset + i16::from(fault == "offset"),
    );
    assert_eq!(kind, actual);
    assert_eq!(kind, w.theme);
    for (a, b) in [(c.list, old.list), (w.base.list, old_wifi.base.list)] {
        assert_eq!(a.screen, b.screen);
        assert_eq!(a.area, b.area);
        assert_eq!(a.font, b.font);
    }
    macro_rules! equal {
        ($a:expr,$b:expr,$($field:ident),+) => {$(assert_eq!($a.$field,$b.$field,stringify!($field));)+};
    }
    equal!(
        c,
        old,
        safe,
        touch,
        hints_height,
        small_font,
        title_font,
        notice_font,
        space_md,
        button_height,
        control_radius
    );
    equal!(w, old_wifi, language, legacy_body_font);
    equal!(
        w.base,
        old_wifi.base,
        safe,
        touch,
        small_font,
        fixed_font,
        help_font
    );
    assert_eq!(hit, old.search_button);
}
fn main() {
    let fault = std::env::args().nth(1).unwrap_or_default();
    let mut count = 0;
    for panel in 0..2 {
        for turn in 0..4 {
            for touch in 0..2 {
                for bezel in [0, 3] {
                    for (offset, line, drop) in [(-4, 17, -7), (0, 28, 0), (6, 44, 6)] {
                        for page in 0..5 {
                            for notice in [false, true] {
                                for theme in 0..4 {
                                    // SAFETY: The native fixture is used by this thread alone.
                                    unsafe { prepare(panel, turn, theme, touch, offset, bezel) };
                                    check(page, notice, line, drop, &fault);
                                    count += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    assert_eq!(count, 3840);
}
