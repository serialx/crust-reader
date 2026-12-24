//! Exercise the production Rust consumer with native reader-action rows.
#![allow(dead_code)]
#[path = "../../../rust/crates/xp-ffi/src/app"]
mod app {
    use xp_ui::boot::sleep::{Capture, Recipe, Rows};

    #[path = "epub/band_geometry.rs"]
    mod band_geometry;
    #[path = "presentation_source.rs"]
    mod presentation_source;
    #[path = "sleep_device/rows.rs"]
    mod rows;
    #[path = "sleep.rs"]
    mod sleep;
    use band_geometry::BandGeometry;
    use sleep::Entry;

    type Raw = *mut core::ffi::c_void;
    type Previous = Rows<rows::Detached>;
    fn geometry() -> BandGeometry {
        BandGeometry::current()
    }

    extern "C" {
        fn begin_activity();
        fn update(install: bool, completed: i32, remember: bool);
        fn end_activity();
        fn change_width(fail: bool);
        fn finish();
    }

    fn verify(bytes: &[u8], first: usize, count: usize, inverted: bool) {
        assert_eq!(bytes.len(), count * 99);
        for (i, &byte) in bytes.iter().enumerate() {
            let page = (first * 99 + i) as u8;
            let layered = (page ^ 0x5a).wrapping_add(7);
            assert_eq!(byte, if inverted { !layered } else { layered }, "byte {i}");
        }
    }

    fn replay(fail: bool) {
        unsafe {
            begin_activity();
            if !fail {
                update(false, 528, true);
                update(true, 527, true);
                update(true, 528, false);
            }
            update(true, 528, true);
        }
        let mut previous = rows::capture(Capture::Repeat).expect("capture");
        unsafe { end_activity() };
        assert!(previous.prepare());
        let mut message = [0; 48 * 99];
        assert!(previous.message_band(480, 48, &mut message, true));
        verify(&message, 480, 48, true);

        let mut background = Rows::Empty;
        previous.release_pixels_into(&mut background);
        previous.reset();
        assert!(background.band(0, 1).is_none());
        unsafe { change_width(fail) };
        assert_eq!(background.prepare(), !fail, "repeat preparation");
        if fail {
            assert!(matches!(background, Rows::Empty));
        } else {
            for (first, count) in [(480, 48), (400, 80), (400, 80), (0, 1)] {
                let band = background.band(first, count).expect("repeat band");
                verify(band, first as usize, count as usize, false);
            }
        }
        drop(background);
        unsafe { finish() };
    }

    pub fn run() {
        replay(false);
        replay(true);
    }
}
fn main() {
    app::run()
}
