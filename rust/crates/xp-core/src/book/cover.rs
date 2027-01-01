#![forbid(unsafe_code)]
use super::css::raster_kind;
#[repr(u32)]
pub enum Operation {
    TargetExists = 0,
    CacheLoaded = 1,
    CopyCover = 2,
    BorrowCover = 3,
    IsText = 4,
    ConvertText = 5,
    CompanionCover = 6,
    NewSource = 7,
    SourceZipOpen = 8,
    ParseSource = 9,
    ReleaseSourceZip = 10,
    HasProtection = 11,
    OpenProtection = 12,
    SetupCache = 13,
    SourceCover = 14,
    MakeRasterSource = 15,
    ExtractRaster = 16,
    OpenSource = 17,
    OpenTarget = 18,
    CloseSource = 19,
    CloseTarget = 20,
    RemoveSource = 21,
    RemoveTarget = 22,
    CreateEmpty = 23,
    PrepareGifTarget = 24,
    Lock = 25,
    Unlock = 26,
    MakeGifPaths = 27,
    ExtractGif = 28,
    RenameTarget = 29,
    ExistsSource = 30,
    ExistsTargetTemp = 31,
    RemoveTargetTemp = 32,
    ReleaseGifHandles = 33,
}
#[repr(u32)]
pub enum Diagnostic {
    CacheCover = 0,
    EmptyCover = 1,
    JpegCoverStart = 2,
    PngCoverStart = 3,
    CoverConvertFailed = 4,
    JpegCoverEnd = 5,
    PngCoverEnd = 6,
    UnsupportedCover = 7,
    CacheThumb = 8,
    OomSource = 9,
    OpenSourceMetadata = 10,
    EmptyThumb = 11,
    JpegThumbStart = 12,
    PngThumbStart = 13,
    JpegThumbFailed = 14,
    PngThumbFailed = 15,
    JpegThumbEnd = 16,
    PngThumbEnd = 17,
    UnsupportedThumb = 18,
    GifLock = 19,
    GifOpenSource = 20,
    GifOpenTarget = 21,
    GifRename = 22,
    GifRemoveTemp = 23,
    PngCoverFailed = 24,
}
pub trait Cover {
    fn call(&mut self, op: Operation, argument: u32) -> bool;
    fn log(&mut self, event: Diagnostic, argument: u32);
    fn href_len(&mut self) -> usize;
    fn href(&mut self) -> Option<&[u8]>;
    fn convert_image(&mut self, kind: u32, thumb: bool, width: i32, height: i32) -> bool;
}
impl dyn Cover + '_ {
    fn convert(&mut self, kind: u32, thumb: bool, height: i32) -> bool {
        let width = if thumb {
            (height as f64 * 0.6) as i32
        } else {
            0
        };
        self.convert_image(kind, thumb, width, height)
    }
}
use Diagnostic as D;
use Operation as O;
fn remove_gif(s: &mut dyn Cover, target: bool) {
    let (remove, exists) = if target {
        (O::RemoveTargetTemp, O::ExistsTargetTemp)
    } else {
        (O::RemoveSource, O::ExistsSource)
    };
    if !s.call(remove, 0) && s.call(exists, 0) {
        s.log(D::GifRemoveTemp, target as u32);
    }
}
fn gif(s: &mut dyn Cover, thumb: bool, height: i32) -> bool {
    s.call(O::PrepareGifTarget, 0);
    if !s.call(O::Lock, 0) {
        s.log(D::GifLock, 0);
        return false;
    }
    let result = gif_locked(s, thumb, height);
    s.call(O::ReleaseGifHandles, 0);
    s.call(O::Unlock, 0);
    result
}
fn gif_locked(s: &mut dyn Cover, thumb: bool, height: i32) -> bool {
    if s.call(O::TargetExists, 0) {
        return true;
    }
    s.call(O::MakeGifPaths, 0);
    if !s.call(O::ExtractGif, 0) {
        return false;
    }
    if !s.call(O::OpenSource, 0) {
        s.log(D::GifOpenSource, 0);
        remove_gif(s, false);
        return false;
    }
    if !s.call(O::OpenTarget, 0) {
        s.log(D::GifOpenTarget, 0);
        s.call(O::CloseSource, 0);
        remove_gif(s, false);
        remove_gif(s, true);
        return false;
    }
    let converted = s.convert(3, thumb, height);
    let source_closed = s.call(O::CloseSource, 0);
    let output_closed = s.call(O::CloseTarget, 0);
    let mut success = converted && source_closed && output_closed;
    remove_gif(s, false);
    if success && !s.call(O::RenameTarget, 0) {
        s.log(D::GifRename, 0);
        success = false;
    }
    if !success {
        remove_gif(s, true);
    }
    success
}
fn raster(s: &mut dyn Cover, kind: u32, thumb: bool, height: i32) -> bool {
    let (start, failed, end) = match (kind, thumb) {
        (1, false) => (D::JpegCoverStart, D::CoverConvertFailed, D::JpegCoverEnd),
        (2, false) => (D::PngCoverStart, D::PngCoverFailed, D::PngCoverEnd),
        (1, true) => (D::JpegThumbStart, D::JpegThumbFailed, D::JpegThumbEnd),
        _ => (D::PngThumbStart, D::PngThumbFailed, D::PngThumbEnd),
    };
    s.log(start, 0);
    s.call(O::MakeRasterSource, kind);
    if !s.call(O::ExtractRaster, 0) || !s.call(O::OpenSource, 0) || !s.call(O::OpenTarget, 0) {
        return false;
    }
    let success = s.convert(kind, thumb, height);
    s.call(O::CloseSource, 0);
    s.call(O::CloseTarget, 0);
    s.call(O::RemoveSource, 0);
    if !success {
        s.log(failed, 0);
        s.call(O::RemoveTarget, 0);
    }
    s.log(end, success as u32);
    success
}
/// The target has been checked and the cache is ready. Borrow the href
/// again after the text check, which can change the source.
pub fn from_href(s: &mut dyn Cover, thumb: bool, height: i32) -> bool {
    if s.href_len() == 0 {
        s.log(if thumb { D::EmptyThumb } else { D::EmptyCover }, 0);
        return false;
    }
    if s.call(O::IsText, 0) {
        return s.call(O::ConvertText, 0);
    }
    let Some(href) = s.href() else {
        return false;
    };
    let kind = raster_kind(href);
    match kind {
        1 | 2 => raster(s, kind, thumb, height),
        3 => gif(s, thumb, height),
        _ => {
            s.log(
                if thumb {
                    D::UnsupportedThumb
                } else {
                    D::UnsupportedCover
                },
                0,
            );
            if thumb {
                s.call(O::CreateEmpty, 0);
            }
            false
        }
    }
}
pub fn generate(s: &mut dyn Cover, mode: u32, height: i32) -> bool {
    if mode > 2 {
        return false;
    }
    if s.call(O::TargetExists, 0) {
        return true;
    }
    match mode {
        0 | 1 => {
            if !s.call(O::CacheLoaded, 0) {
                s.log(
                    if mode == 0 {
                        D::CacheCover
                    } else {
                        D::CacheThumb
                    },
                    0,
                );
                return false;
            }
            s.call(
                if mode == 0 {
                    O::CopyCover
                } else {
                    O::BorrowCover
                },
                0,
            );
        }
        2 => {
            if s.call(O::IsText, 0) {
                s.call(O::CompanionCover, 0);
                if s.href_len() == 0 {
                    return false;
                }
                s.call(O::SetupCache, 0);
                return from_href(s, true, height);
            }
            if !s.call(O::NewSource, 0) {
                s.log(D::OomSource, 0);
                return false;
            }
            if !s.call(O::SourceZipOpen, 0) {
                s.log(D::OpenSourceMetadata, 0);
                return false;
            }
            if !s.call(O::ParseSource, 0) {
                return false;
            }
            s.call(O::ReleaseSourceZip, 0);
            if !s.call(O::HasProtection, 0) && !s.call(O::OpenProtection, 0) {
                return false;
            }
            s.call(O::SetupCache, 0);
            s.call(O::SourceCover, 0);
        }
        _ => {}
    }
    from_href(s, mode != 0, height)
}

#[repr(u32)]
pub enum GifOperation {
    Open,
    Stream,
    Close,
    Remove,
    Exists,
}
#[repr(u32)]
pub enum GifDiagnostic {
    Open,
    Stream,
    Remove,
}
pub trait GifExtract {
    fn call(&mut self, operation: GifOperation) -> bool;
    fn log(&mut self, event: GifDiagnostic);
}
pub fn extract_gif(s: &mut dyn GifExtract) -> bool {
    let mut success = false;
    if !s.call(GifOperation::Open) {
        s.log(GifDiagnostic::Open);
    } else {
        let streamed = s.call(GifOperation::Stream);
        let closed = s.call(GifOperation::Close);
        success = streamed && closed;
        if !success {
            s.log(GifDiagnostic::Stream);
        }
    }
    s.call(GifOperation::Close);
    if !success && !s.call(GifOperation::Remove) && s.call(GifOperation::Exists) {
        s.log(GifDiagnostic::Remove);
    }
    success
}
