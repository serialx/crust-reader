#![forbid(unsafe_code)]
//! A selected BMP stays open through conversion, the cache attempt and any
//! direct retry. Directory selection and its delay precede this transaction.
use super::{Header, Paint, Screen};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Source {
    Ready,
    Cache,
    Original { thresholds: bool },
}

pub trait Wallpaper {
    type Paths;
    type Output;
    type File;
    type Image<'a>
    where
        Self::File: 'a;
    fn parse<'a>(
        &self,
        file: &'a mut Self::File,
        source: Source,
    ) -> Paint<(Self::Image<'a>, Header, bool)>
    where
        Self::File: 'a;
    fn complete(&self, bitmap: &Self::Image<'_>) -> bool;
    fn paths(
        &self,
        file: &mut Self::File,
        screen: Screen,
        original: bool,
        native: bool,
    ) -> Paint<Self::Paths>;
    fn exists(&self, paths: &Self::Paths) -> bool;
    fn create(&self, paths: &Self::Paths) -> Option<Self::Output>;
    fn convert(
        &self,
        file: &mut Self::File,
        out: &mut Self::Output,
        crop: bool,
        original: bool,
    ) -> bool;
    fn close(&self, out: Self::Output) -> bool;
    fn rename(&self, paths: &Self::Paths) -> bool;
    fn remove_temp(&self, paths: &Self::Paths);
    fn cached(&self, paths: &Self::Paths) -> Option<Self::File>;
    fn remove_invalid(&self, paths: &Self::Paths);
    fn paint(
        &mut self,
        bitmap: Self::Image<'_>,
        source: Source,
        paths: Option<&Self::Paths>,
    ) -> Paint;
}

pub fn custom<W: Wallpaper>(
    io: &mut W,
    file: &mut W::File,
    screen: Screen,
    supported: bool,
) -> Paint {
    let native = {
        let (image, h, native) = io.parse(file, Source::Ready)?;
        if native && (h.width, h.height) == (screen.width, screen.height) {
            return io.paint(image, Source::Ready, None);
        }
        native
    };
    let original = screen.original(supported);
    // Borrow both path buffers in the original result across conversion and cache reads.
    if let Ok(ref paths) = io.paths(file, screen, original, native) {
        if !io.exists(paths) {
            let ok = io.create(paths).is_some_and(|mut out| {
                let converted = io.convert(file, &mut out, screen.crop, original);
                io.close(out) && converted
            });
            if !ok || !io.rename(paths) {
                io.remove_temp(paths);
            }
        }
        if let Some(mut cached) = io.cached(paths) {
            if let Ok((image, _, _)) = io.parse(&mut cached, Source::Cache) {
                if io.complete(&image) {
                    return io.paint(image, Source::Cache, Some(paths));
                }
            }
            drop(cached);
            io.remove_invalid(paths);
        }
    }
    let source = Source::Original {
        thresholds: original,
    };
    let (image, _, _) = io.parse(file, source)?;
    io.paint(image, source, None)
}
