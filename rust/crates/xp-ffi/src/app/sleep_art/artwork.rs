#![allow(unsafe_code)]
//! The same HAL file remains open from a successful header probe through transfer.
//! A second, independently positioned decoder supplies resident rows. Nothing
//! installed on the panel owns a file, decoder or path.
use super::{
    files::{Files, Kind},
    *,
};
use core::ffi::CStr;

/// The file owns its decoder. Parsing replaces any old decoder, including on
/// failure. Release the probe before reading the identity or running conversion.
pub trait Picture: Bitmap + Input {
    /// Returns the native palette flag for a valid image.
    fn parse(&mut self, source: Source) -> Paint<bool>;
    fn complete(&self) -> bool;
    fn release_probe(&mut self);
    fn identity(&self) -> (usize, u32);
}

/// # Safety
/// png() lends services for the open file only, valid through the synchronous
/// probe or decode. The context must not depend on a movable file's address
/// after that call. Refuse files larger than u32::MAX before constructing
/// the services. Use native_path_hash for hash(), never a Rust hasher.
pub unsafe trait Storage: Files<File: Picture> {
    type Output;
    fn exists(&self, path: &CStr) -> bool;
    fn hash(&self, bytes: &[u8]) -> u64;
    fn gray_tag(&self) -> &str;
    fn create(&self, path: &CStr) -> Option<Self::Output>;
    fn convert(
        &self,
        file: &mut Self::File,
        out: &mut Self::Output,
        crop: bool,
        original: bool,
    ) -> bool;
    fn close(&self, out: Self::Output) -> bool;
    fn rename(&self, from: &CStr, to: &CStr) -> bool;
    fn remove(&self, path: &CStr);
    fn png(&self, file: &mut Self::File) -> Paint<crate::png::Callbacks>;
}

fn open<C: Storage>(card: &C, path: &CStr, source: Source) -> Paint<C::File> {
    let mut file = card.open(path).ok_or(Refused)?;
    file.parse(source)?;
    Ok(file)
}

pub struct Artwork<'a, C, S, D> {
    pub card: &'a C,
    pub scratch: &'a mut S,
    pub out: &'a mut D,
    pub panel: &'a Panel,
    pub screen: Screen,
}

struct Paper<'a, C, Draw> {
    path: &'a CStr,
    card: &'a C,
    draw: Draw,
}

impl<C: Storage, Draw> Wallpaper for Paper<'_, C, Draw>
where
    Draw: FnMut(&CStr, &mut C::File, Source) -> Paint,
{
    type Paths = Paths;
    type File = C::File;
    type Output = C::Output;
    type Image<'a>
        = &'a mut C::File
    where
        Self::File: 'a;
    fn parse<'a>(
        &self,
        file: &'a mut C::File,
        source: Source,
    ) -> Paint<(Self::Image<'a>, Header, bool)>
    where
        Self::File: 'a,
    {
        let native = file.parse(source)?;
        let h = file.header();
        Ok((file, h, native))
    }
    fn complete(&self, file: &Self::Image<'_>) -> bool {
        file.complete()
    }
    fn paths(
        &self,
        file: &mut C::File,
        screen: Screen,
        original: bool,
        native: bool,
    ) -> Paint<Paths> {
        file.release_probe();
        let card = self.card;
        Paths::make(
            self.path,
            file.identity(),
            screen,
            original,
            native,
            card.gray_tag(),
            |bytes| card.hash(bytes),
        )
    }
    fn exists(&self, p: &Paths) -> bool {
        self.card.exists(p.final_name())
    }
    fn create(&self, p: &Paths) -> Option<C::Output> {
        self.card.create(p.temporary())
    }
    fn convert(&self, file: &mut C::File, out: &mut C::Output, crop: bool, original: bool) -> bool {
        self.card.convert(file, out, crop, original)
    }
    fn close(&self, out: C::Output) -> bool {
        self.card.close(out)
    }
    fn rename(&self, p: &Paths) -> bool {
        self.card.rename(p.temporary(), p.final_name())
    }
    fn remove_temp(&self, p: &Paths) {
        self.card.remove(p.temporary())
    }
    fn cached(&self, p: &Paths) -> Option<C::File> {
        self.card.open(p.final_name())
    }
    fn remove_invalid(&self, p: &Paths) {
        self.card.remove(p.final_name())
    }
    fn paint(&mut self, file: Self::Image<'_>, source: Source, p: Option<&Paths>) -> Paint {
        let path = p.map_or(self.path, Paths::final_name);
        (self.draw)(path, file, source)
    }
}

fn wallpaper<C: Storage>(
    card: &C,
    screen: Screen,
    panel: &Panel,
    mut draw: impl FnMut(&CStr, &mut C::File, Source) -> Paint,
) -> bool {
    files::paint(card, Kind::Standard, |path| {
        let Some(ref mut file) = card.open(path) else {
            return false;
        };
        custom(
            &mut Paper {
                path,
                card,
                draw: &mut draw,
            },
            file,
            screen,
            panel.direct || panel.absolute,
        )
        .is_ok()
    })
}

pub fn probe<C: Storage>(
    card: &C,
    screen: Screen,
    path: &CStr,
    scratch: &mut impl Scratch,
) -> Paint<Png> {
    if !card.exists(path) {
        return Err(Refused);
    }
    scratch.because(Reason::Unreadable);
    let mut file = card.open(path).ok_or(Refused)?;
    unsafe { Png::probe(screen, &card.png(&mut file)?) }
}

#[cfg(feature = "display-uc8253")]
#[inline(never)]
pub fn decode<C: Storage>(
    card: &C,
    mut file: C::File,
    png: &Png,
    dest: Destination<'_>,
    s: &mut impl Scratch,
) -> Paint {
    unsafe { png.decode(&card.png(&mut file)?, dest, s) }
}

/// Try each overlay. A picture that is there but not shown leaves a message.
fn overlays<C: Storage, S: Scratch>(
    card: &C,
    scratch: &mut S,
    mut draw: impl FnMut(&CStr, &mut S) -> Paint,
) -> bool {
    scratch.because(Reason::Missing);
    let shown = files::paint(card, Kind::Overlay, |path| {
        let shown = draw(path, scratch).is_ok();
        if !shown {
            scratch.left_out(Some(path));
        }
        shown
    });
    if !shown {
        scratch.left_out(None);
    }
    shown
}

#[cfg(feature = "display-uc8253")]
impl<C: Storage, S: Scratch, D: Bands> Artwork<'_, C, S, D> {
    #[inline(never)]
    pub fn wallpaper(&mut self) -> bool {
        wallpaper(self.card, self.screen, self.panel, |path, file, source| {
            self.plain(path, file.header(), source, BitmapPass::Standalone)
        })
    }

    #[inline(never)]
    fn plain(&mut self, path: &CStr, h: Header, source: Source, pass: BitmapPass) -> Paint {
        let shown = bitmap(
            pass,
            self.screen,
            self.panel,
            h,
            self.scratch,
            || open(self.card, path, source),
            self.out,
        );
        if shown.is_err() {
            self.scratch.left_out(Some(path));
        }
        shown
    }

    /// Call after book_owner::sleep::lookup returns and its codec loan closes.
    #[inline(never)]
    pub fn draw_cover(&mut self, path: &CStr, overlay: bool) -> Cover {
        // Keep the file open through both attempts. Only the header goes to the painter.
        let file = open(self.card, path, Source::Ready);
        band_cover(
            self,
            file.as_ref().ok().map(Bitmap::header),
            overlay,
            |a| a.out.reset_background(),
            |a, h| {
                a.overlay(Some(&(path, *h)), false)
                    .then_some(())
                    .ok_or(Refused)
            },
            |a, h, pass| a.plain(path, *h, Source::Ready, pass),
        )
    }

    pub fn page_overlay(&mut self, invert: bool) -> bool {
        self.overlay(None, invert)
    }

    #[inline(never)]
    fn overlay(&mut self, cover: Option<&(&CStr, Header)>, invert: bool) -> bool {
        let (card, screen, panel) = (self.card, self.screen, self.panel);
        let out = &mut *self.out;
        overlays(card, self.scratch, |path, scratch| {
            Artwork {
                card,
                scratch,
                out: &mut *out,
                panel,
                screen,
            }
            .layer(path, cover, invert)
        })
    }

    #[inline(never)]
    pub fn layer(&mut self, path: &CStr, cover: Option<&(&CStr, Header)>, invert: bool) -> Paint {
        let card = self.card;
        let screen = self.screen;
        let background = match cover {
            None => Background::Page { invert },
            Some(&(name, original)) => Background::Cover {
                original,
                reopen: move || open(card, name, Source::Ready),
            },
        };
        if files::png(path.to_bytes()) {
            let png = probe(card, screen, path, self.scratch)?;
            return composite(
                screen,
                self.panel,
                background,
                Overlay::Png(&png),
                self.scratch,
                self.out,
                |frame, s| {
                    decode(
                        card,
                        card.open(path).ok_or(Refused)?,
                        &png,
                        Destination::Dense(frame),
                        s,
                    )
                },
            );
        }
        let mut file = card.open(path).ok_or(Refused)?;
        self.scratch.because(Reason::Unreadable);
        if let Some(mut pixels) = alpha(&mut file, self.scratch)? {
            return composite(
                screen,
                self.panel,
                background,
                Overlay::Alpha,
                self.scratch,
                self.out,
                |frame, s| frame.alpha(screen, &mut pixels, s),
            );
        }
        file.parse(Source::Ready)?;
        let h = file.header();
        file.release_probe();
        composite(
            screen,
            self.panel,
            background,
            Overlay::Regular { gray: h.gray },
            self.scratch,
            self.out,
            |frame, s| {
                let mut image = open(card, path, Source::Ready)?;
                frame.regular(screen, h, &mut image, s)
            },
        )
    }
}

/// The framebuffer renderer redraws the same file for each pass. Only PNG
/// reopens by name, using Png::buffered on each new loan. For Alpha use
/// Alpha::draw with the renderer's current absolute flag.
pub enum Foreground<'a, F> {
    Regular(&'a mut F),
    Alpha(bmp::Alpha<'a, F>),
    Png(&'a CStr, Png),
}

/// The parent is either the current framebuffer or a live cover. Only lend
/// the cover to rewind_cover / draw_cover when gray_cover is true.
pub trait Surface<F> {
    fn foreground<'a>(
        &'a mut self,
        source: Foreground<'a, F>,
        gray_cover: bool,
    ) -> impl Buffered + 'a
    where
        F: 'a;
}
pub trait Framebuffer<F>: Surface<F> {
    fn bitmap<'a>(&'a mut self, file: &'a mut F) -> impl Buffered + Surface<F> + 'a
    where
        F: 'a;
}

#[inline(never)]
fn on_buffer<C: Storage>(
    card: &C,
    screen: Screen,
    base: Base,
    scratch: &mut impl Scratch,
    out: &mut impl Surface<C::File>,
    over_cover: bool,
    gray_cover: bool,
) -> Paint {
    overlays(card, scratch, |path, scratch| {
        if files::png(path.to_bytes()) {
            let png = probe(card, screen, path, scratch)?;
            return buffered(
                &mut out.foreground(Foreground::Png(path, png), gray_cover),
                screen,
                Layer::Png { over_cover },
                gray_cover,
                base,
            );
        }
        let mut file = card.open(path).ok_or(Refused)?;
        scratch.because(Reason::Unreadable);
        if let Some(pixels) = alpha(&mut file, scratch)? {
            return buffered(
                &mut out.foreground(Foreground::Alpha(pixels), gray_cover),
                screen,
                Layer::Alpha,
                gray_cover,
                base,
            );
        }
        file.parse(Source::Ready)?;
        let gray = file.header().gray;
        let mut bound = out.foreground(Foreground::Regular(&mut file), gray_cover);
        buffered(
            &mut bound,
            screen,
            Layer::Regular { gray },
            gray_cover,
            base,
        )
    })
    .then_some(())
    .ok_or(Refused)
}

impl<C: Storage, S: Scratch, D: Framebuffer<C::File>> Artwork<'_, C, S, D> {
    pub fn buffered_wallpaper(&mut self) -> bool {
        let screen = self.screen;
        let base = self.panel.buffered_base();
        wallpaper(self.card, screen, self.panel, |_, file, _| {
            let gray = file.header().gray;
            buffered(
                &mut self.out.bitmap(file),
                screen,
                Layer::Bitmap {
                    clean_first: true,
                    gray,
                },
                false,
                base,
            )
        })
    }

    pub fn buffered_overlay(&mut self) -> bool {
        on_buffer(
            self.card,
            self.screen,
            self.panel.buffered_base(),
            self.scratch,
            self.out,
            false,
            false,
        )
        .is_ok()
    }

    #[inline(never)]
    pub fn buffered_book(&mut self, path: &CStr, overlay: bool) -> Cover {
        let Ok(mut file) = open(self.card, path, Source::Ready) else {
            return Cover::Unavailable;
        };
        let gray = file.header().gray;
        let mut image = self.out.bitmap(&mut file);
        let base = self.panel.buffered_base();
        if !overlay {
            let _ = buffered(
                &mut image,
                self.screen,
                Layer::Bitmap {
                    clean_first: true,
                    gray,
                },
                false,
                base,
            );
            return Cover::Shown;
        }
        buffered_cover(&mut image, self.screen, gray, base, |out, gray_cover| {
            on_buffer(
                self.card,
                self.screen,
                base,
                self.scratch,
                out,
                true,
                gray_cover,
            )
        })
    }
}
