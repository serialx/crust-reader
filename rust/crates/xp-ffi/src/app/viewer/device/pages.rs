//! Packed pages by address. The panel source, detached rows and native frames share them.
use super::{
    bands::{prepare, raw, Prepare},
    pack::{self, Heap, Open},
    page::{self, Area, Packing, Page},
    physical::{self, GlyphTarget},
    *,
};
use crate::app::Box;

pub(super) use page::{logical, release, write};

fn target() -> Option<GlyphTarget> {
    let target = unsafe { physical::target() };
    (target.width == panel::width() && target.height == panel::height()).then_some(target)
}

/// Pack an open BMP. `dither` is for this read only.
#[inline(never)]
pub(super) fn bitmap(file: &mut Bitmap, size: &Size, dither: bool) -> Result<Raw> {
    let (reader, file) = file.get().ok_or(Error::Io)?.split();
    let mut open = Open {
        reader,
        file,
        shortage: false,
    };
    let page = pack::pack(
        &mut open,
        &target().ok_or(Error::Shortage)?,
        size.absolute,
        dither,
        panel::inverted(),
        &mut Heap,
    )
    .map_err(error)?;
    Ok(Box::into_raw(page).cast())
}
/// An empty page for the picture decoders. `write` fills it.
pub(super) fn empty(size: &Size) -> Result<Raw> {
    let area = Area {
        x: size.x,
        y: size.y,
        width: size.width,
        height: size.height,
    };
    let packing = if size.gray {
        Packing::Levels
    } else {
        Packing::Paper
    };
    target()
        .and_then(|target| Page::new(&target, area, size.gray, size.absolute, packing))
        .map(|page| Box::into_raw(page).cast())
        .ok_or(Error::Shortage)
}
pub(super) unsafe fn generation(page: Raw) -> u32 {
    (*page.cast::<Page>()).generation(physical::target().orientation)
}

/// ViewerHints.cpp draws the hints with the native theme and keeps the end of each row.
#[repr(C)]
struct Hints {
    page: Raw,
    image: unsafe extern "C" fn(*const c_void, &GlyphTarget, u8),
    edge: unsafe extern "C" fn(Raw, u8) -> *mut u8,
    flags: u8,
    /// Without the two gray planes.
    mono: bool,
    absolute: bool,
}
pub(super) unsafe fn hints(page: Raw, flags: u8, mono: bool) -> bool {
    let p = &*page.cast::<Page>();
    p.complete()
        && prepare(
            Prepare::Capture,
            raw(&mut Hints {
                page,
                image: page::image,
                edge: page::edge,
                flags,
                mono: mono || !p.gray,
                absolute: p.absolute,
            }),
        )
}
