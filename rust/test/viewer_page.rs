// SAFETY(unsafe_code): the image and retained glyph fixtures lend a valid page and target.
use super::*;

/// Return the page and the operations a fixture can perform on its loan.
/// The creator chooses the destructor even when allocation fails.
#[repr(C)]
pub(in crate::app) struct Fixture {
    page: Option<Box<Page>>,
    release: extern "C" fn(Option<Box<Page>>),
    next: unsafe extern "C" fn(&mut Page, &mut GlyphTarget, u8) -> bool,
}

impl From<Option<Box<Page>>> for Fixture {
    fn from(page: Option<Box<Page>>) -> Self {
        Self {
            page,
            release,
            next,
        }
    }
}

#[no_mangle]
extern "C" fn xp_test_viewer_page(
    target: &GlyphTarget,
    area: &[i32; 4],
    gray: bool,
    absolute: bool,
    packing: u8,
) -> Fixture {
    let [x, y, width, height] = *area;
    let area = Area {
        x,
        y,
        width,
        height,
    };
    let packing = [Packing::Levels, Packing::Paper, Packing::Scaled][usize::from(packing)];
    Page::new(target, area, gray, absolute, packing).into()
}
#[no_mangle]
unsafe extern "C" fn xp_test_viewer_page_paint(
    page: &Page,
    target: &GlyphTarget,
    pass: u8,
    generation: Option<&mut u32>,
) -> bool {
    if let Some(slot) = generation {
        *slot = page.generation(target.orientation);
    }
    page.paint(target, pass);
    page.complete()
}

unsafe extern "C" fn next(page: &mut Page, band: &mut GlyphTarget, pass: u8) -> bool {
    // SAFETY: the fixture owns the same adjacent 16-row bands as the firmware.
    hints::next(page, band, pass)
}

extern "C" fn release(page: Option<Box<Page>>) {
    drop(page);
}
