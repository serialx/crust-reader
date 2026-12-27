#![forbid(unsafe_code)]
use super::{Bitmap, Filter, Frame, Header, Paint, Png, Reason, Refused, Scratch, Screen};

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Plane {
    Bw,
    Lsb,
    Msb,
}
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Base {
    Half,
    Direct,
    Absolute,
}
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum BitmapPass {
    Standalone,
    OverlayFallback,
}
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Cover {
    Unavailable,
    Shown,
    Default,
}

/// Entry retains the previous page until the cover header was accepted.
/// Failure after that point must never retry an overlay against the page.
pub fn band_cover<T, B>(
    target: &mut T,
    candidate: Option<B>,
    overlay: bool,
    reset: impl FnOnce(&mut T),
    compose: impl FnOnce(&mut T, &B) -> Paint,
    plain: impl FnOnce(&mut T, &B, BitmapPass) -> Paint,
) -> Cover {
    let Some(book) = candidate else {
        return Cover::Unavailable;
    };
    if !overlay {
        return if plain(target, &book, BitmapPass::Standalone).is_ok() {
            Cover::Shown
        } else {
            Cover::Unavailable
        };
    }
    reset(target);
    if compose(target, &book).is_ok() || plain(target, &book, BitmapPass::OverlayFallback).is_ok() {
        Cover::Shown
    } else {
        Cover::Default
    }
}

pub trait Transfer {
    fn half(&mut self);
    fn base(&mut self, mode: Base) -> bool;
    fn copy(&mut self, plane: Plane);
    fn display_gray(&mut self);
}

pub trait Bands: Transfer {
    fn blank(&mut self);
    fn has_background(&self) -> bool;
    fn prepare_background(&mut self) -> Paint;
    fn reset_background(&mut self);
    /// Copy the page into the frame, again while `Frame::page_again` asks for it,
    /// and give its pixels back before the decode.
    fn copy_background(&mut self, frame: &mut Frame, invert: bool) -> Paint;
    fn pass(&mut self, plane: Plane);
    // The source is lent only until uninstall. Its first band can be requested immediately.
    fn install(&mut self, frame: &Frame, absolute: bool, invert: bool) -> Paint;
    fn uninstall(&mut self);
}

pub struct Panel {
    pub ssd: bool,
    pub ultra_x4: bool,
    pub inverted: bool,
    pub absolute: bool,
    pub direct: bool,
}

impl Panel {
    fn supports(&self, base: Base) -> bool {
        match base {
            Base::Direct => self.direct,
            Base::Absolute => self.absolute,
            Base::Half => true,
        }
    }

    pub fn buffered_base(&self) -> Base {
        if self.direct {
            Base::Direct
        } else if self.absolute {
            Base::Absolute
        } else {
            Base::Half
        }
    }
}

#[derive(Clone, Copy)]
pub enum Overlay<'a> {
    Regular { gray: bool },
    Alpha,
    Png(&'a Png),
}

pub enum Background<B> {
    Page { invert: bool },
    Cover { original: Header, reopen: B },
}

/// Reopen the overlay only after the cover closes, except for PNG which
/// must be decoded between the middle and outer cover windows.
pub fn composite<B: Bitmap, S: Scratch>(
    screen: Screen,
    panel: &Panel,
    background: Background<impl FnOnce() -> Paint<B>>,
    art: Overlay<'_>,
    scratch: &mut S,
    out: &mut impl Bands,
    mut paint: impl FnMut(&mut Frame, &mut S) -> Paint,
) -> Paint {
    let gray = !matches!(art, Overlay::Regular { gray: false });
    // Borrow each frame in its result slot to keep a second copy off the sleep stack.
    match background {
        Background::Page { invert } => {
            // A missing receipt cannot supply the pixels below either kind of overlay.
            if !out.has_background() {
                scratch.because(Reason::Page);
                return Err(Refused);
            }
            if !matches!(art, Overlay::Png(png) if png.dense(screen)) {
                let Ok(ref mut frame) = Frame::overlay(screen) else {
                    return Err(Refused);
                };
                let drawn = paint(frame, scratch);
                if !frame.failed {
                    drawn?;
                    return frame.show(panel, gray, invert, scratch, out);
                }
                if !matches!(art, Overlay::Png(_)) && frame.settle(scratch) {
                    scratch.because(Reason::Page);
                    out.copy_background(frame, invert)?;
                    frame.page_again();
                    paint(frame, scratch)?;
                    return frame.show(panel, gray, false, scratch, out);
                }
                // The blocks go back. The whole panel needs less than they would.
            }
            let Ok(ref mut frame) = Frame::page(screen, scratch) else {
                return Err(Refused);
            };
            scratch.because(Reason::Page);
            out.copy_background(frame, invert)?;
            paint(frame, scratch)?;
            frame.show(panel, gray, false, scratch, out)
        }
        Background::Cover { original, reopen } => {
            // Allocation checks on the composite path follow the second open
            // and header parse. A plain bitmap checks before reopening.
            let checked = || {
                let source = reopen()?;
                if panel.inverted {
                    return Err(Refused);
                }
                Ok(source)
            };
            if panel.inverted {
                scratch.because(Reason::Panel);
            }
            let supported = panel.direct || panel.absolute;
            let gray = gray || (original.gray && screen.original(supported));
            let Ok(ref frame) = Frame::cover(
                screen,
                original,
                supported,
                scratch,
                checked,
                if let Overlay::Png(png) = art {
                    Some(png)
                } else {
                    None
                },
                paint,
            ) else {
                return Err(Refused);
            };
            frame.show(panel, gray, false, scratch, out)
        }
    }
}

pub fn bitmap<B: Bitmap>(
    pass: BitmapPass,
    screen: Screen,
    panel: &Panel,
    original: Header,
    scratch: &mut impl Scratch,
    reopen: impl FnOnce() -> Paint<B>,
    out: &mut impl Bands,
) -> Paint {
    if pass == BitmapPass::Standalone {
        out.blank();
    }
    scratch.because(Reason::Panel);
    if panel.inverted {
        return Err(Refused);
    }
    scratch.because(Reason::Unreadable);
    let frame = Frame::plain(screen, original, scratch, reopen)?;
    frame.show(
        panel,
        original.gray && screen.filter == Filter::None,
        screen.filter == Filter::Inverted,
        scratch,
        out,
    )
}

impl Frame {
    pub fn show(
        &self,
        panel: &Panel,
        gray: bool,
        invert: bool,
        scratch: &mut impl Scratch,
        out: &mut impl Bands,
    ) -> Paint {
        scratch.because(Reason::Panel);
        let mode = if panel.ssd {
            Base::Absolute
        } else {
            Base::Direct
        };
        let supported = panel.supports(mode);
        let overlay = self.mask != 0 || self.page;
        let relative = gray
            && !(if overlay { supported } else { panel.absolute })
            && panel.ultra_x4
            && !panel.inverted;
        if self.failed || (gray && !relative && !supported) {
            return Err(Refused);
        }
        if self.mask != 0 {
            scratch.because(Reason::Page);
            out.prepare_background()?;
        }
        // The band source needs one band of memory.
        scratch.because(Reason::Memory);
        if gray && !relative {
            out.pass(Plane::Lsb);
        }
        out.install(
            self,
            if overlay {
                !relative
            } else {
                gray && panel.absolute
            },
            invert,
        )?;
        scratch.because(Reason::Panel);
        let result = if !gray {
            out.half();
            Ok(())
        } else if !relative && !out.base(mode) {
            if overlay {
                out.reset_background();
            }
            Err(Refused)
        } else {
            if relative {
                out.base(Base::Half);
                out.pass(Plane::Lsb);
            }
            out.copy(Plane::Lsb);
            out.pass(Plane::Msb);
            out.copy(Plane::Msb);
            out.display_gray();
            Ok(())
        };
        out.uninstall();
        result
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Layer {
    Bitmap { clean_first: bool, gray: bool },
    Regular { gray: bool },
    Alpha,
    Png { over_cover: bool },
}

pub trait Buffered: Transfer {
    fn blank(&mut self);
    fn clean(&mut self);
    fn clean_before_absolute(&mut self);
    fn clear(&mut self, white: bool);
    fn invert(&mut self);
    fn store_bw(&mut self) -> bool;
    fn restore_bw(&mut self);
    fn mode(&mut self, plane: Plane);
    fn rewind_bitmap(&mut self) -> Paint;
    fn rewind_cover(&mut self) -> Paint;
    fn draw_cover(&mut self) -> Paint;
    fn draw(&mut self, plane: Plane) -> Paint;
}

/// The initial B/W cover is the background, not a separate transfer. The
/// overlay selector borrows its gray source only for the duration of the call.
pub fn buffered_cover<B: Buffered>(
    out: &mut B,
    screen: Screen,
    gray: bool,
    base: Base,
    compose: impl FnOnce(&mut B, bool) -> Paint,
) -> Cover {
    out.clear(true);
    if out.draw(Plane::Bw).is_err() {
        out.clean();
        return Cover::Shown;
    }
    if screen.filter == Filter::Inverted {
        out.invert();
    }
    if compose(out, gray && screen.original(base != Base::Half)).is_ok() {
        return Cover::Shown;
    }
    if out.rewind_bitmap().is_err() {
        return Cover::Default;
    }
    let layer = Layer::Bitmap {
        clean_first: false,
        gray,
    };
    // Bitmap failures clean or retain the display and consume the attempt.
    let _ = buffered(out, screen, layer, false, base);
    Cover::Shown
}

/// A failed gray pass after a successful base is already visible. Preserve
/// that base and stop selection even when the second decode fails.
pub fn buffered(
    out: &mut impl Buffered,
    screen: Screen,
    layer: Layer,
    gray_cover: bool,
    base: Base,
) -> Paint {
    let plain = matches!(layer, Layer::Bitmap { .. });
    let bitmap = matches!(layer, Layer::Bitmap { .. } | Layer::Regular { .. });
    if let Layer::Bitmap { clean_first, .. } = layer {
        if clean_first {
            out.blank();
        }
        out.clear(true);
    }
    if out.draw(Plane::Bw).is_err() {
        if !bitmap {
            return Err(Refused);
        }
        out.clean();
        return Ok(());
    }
    if plain && screen.filter == Filter::Inverted {
        out.invert();
    }
    let gray = match layer {
        Layer::Bitmap { gray, .. } => gray && screen.filter == Filter::None,
        Layer::Regular { gray } => gray || gray_cover,
        Layer::Alpha | Layer::Png { .. } => true,
    };
    let absolute = base != Base::Half;
    if !gray || (!absolute && !out.store_bw()) {
        out.clean();
        return Ok(());
    }
    if absolute
        && !matches!(
            layer,
            Layer::Bitmap {
                clean_first: true,
                ..
            } | Layer::Png { over_cover: false }
        )
    {
        out.clean_before_absolute();
    }
    if !out.base(base) && absolute {
        return if bitmap { Ok(()) } else { Err(Refused) };
    }
    for plane in [Plane::Lsb, Plane::Msb] {
        if bitmap && out.rewind_bitmap().is_err() {
            break;
        }
        if plain {
            out.clear(absolute);
        } else if gray_cover {
            if out.rewind_cover().is_err() {
                break;
            }
            out.clear(true);
        } else if !absolute {
            out.clear(false);
        }
        out.mode(plane);
        if !plain && gray_cover && out.draw_cover().is_err() {
            break;
        }
        if out.draw(plane).is_err() {
            break;
        }
        out.copy(plane);
        if plane == Plane::Msb {
            out.display_gray();
        }
    }
    out.mode(Plane::Bw);
    if !absolute {
        out.restore_bw();
    }
    Ok(())
}
