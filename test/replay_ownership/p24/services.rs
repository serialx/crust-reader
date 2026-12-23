/// The services that the switch binds to the epub leaves, the band geometry and the HAL.
mod panel {
    pub use super::display_source::{DisplayPlaneSource, DisplaySource};
    use super::{physical::GlyphTarget, Raw};
    extern "C" {
        fn p23_inverted() -> bool;
        fn p24_install(source: *mut DisplaySource) -> bool;
        fn p24_abandon();
        fn p24_x4() -> bool;
        fn p24_raster(page: Raw, target: &GlyphTarget, pass: u8) -> bool;
        fn p24_panel(out: *mut [i32; 4]);
    }
    fn fact(index: usize) -> i32 {
        let mut out = [0; 4];
        unsafe { p24_panel(&mut out) };
        out[index]
    }
    pub fn width() -> i32 {
        fact(0)
    }
    pub fn height() -> i32 {
        fact(1)
    }
    pub fn first() -> u16 {
        fact(2) as u16
    }
    pub fn first_rows() -> u16 {
        fact(3) as u16
    }
    pub fn x4() -> bool {
        unsafe { p24_x4() }
    }
    pub fn inverted() -> bool {
        unsafe { p23_inverted() }
    }
    pub unsafe fn install(source: *mut DisplaySource) -> bool {
        p24_install(source)
    }
    pub unsafe fn detach() {
        p24_install(core::ptr::null_mut());
    }
    pub unsafe fn abandon() {
        p24_abandon()
    }
    pub unsafe fn raster(page: Raw, target: &GlyphTarget, pass: u8) -> bool {
        p24_raster(page, target, pass)
    }
}
