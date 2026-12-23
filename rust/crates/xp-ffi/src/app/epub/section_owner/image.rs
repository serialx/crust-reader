//! Image scratch and framebuffer loans end before publishing the resulting paths.
extern crate alloc;
use super::super::{
    abi::XpEpubLeaves,
    book_owner::{log, queries, FileSlot},
    Text,
};
use alloc::vec::Vec;
use core::{
    cell::{Cell, UnsafeCell},
    ffi::c_void,
    ptr::NonNull,
};
use xp_core::image::probe::Probe;
use xp_layout::chapter::assembly::{Error, ImageProbe};

// Physical decoder and framebuffer services never borrow the build owner.
#[derive(Clone, Copy)]
#[repr(C)]
pub(super) struct Physical {
    pub flush: unsafe extern "C" fn(*mut c_void),
    pub lend: unsafe extern "C" fn() -> u8,
    pub restore: unsafe extern "C" fn(u8),
    pub delay: unsafe extern "C" fn(u32),
}

pub(in crate::app::epub) struct FramebufferLoan {
    token: Cell<u8>,
    restore: unsafe extern "C" fn(u8),
}
impl FramebufferLoan {
    pub(in crate::app::epub) fn new(
        lend: unsafe extern "C" fn() -> u8,
        restore: unsafe extern "C" fn(u8),
    ) -> Self {
        Self {
            token: Cell::new(unsafe { lend() }),
            restore,
        }
    }
    pub(in crate::app::epub) fn end(&self) {
        let token = self.token.replace(0);
        if token != 0 {
            unsafe { (self.restore)(token) };
        }
    }
}
impl Drop for FramebufferLoan {
    fn drop(&mut self) {
        self.end();
    }
}

#[derive(Default)]
pub(super) struct Paths {
    pub cache: Text,
    pub source: Text,
}

#[inline(never)]
fn resolve(base: &Text, source: &[u8]) -> Result<Text, Error> {
    let mut combined = Text::default();
    combined
        .assign_parts(&[base.bytes(), source])
        .map_err(|_| Error::Allocation)?;
    let mut decoded = Vec::new();
    decoded
        .try_reserve_exact(combined.bytes().len())
        .map_err(|_| Error::Allocation)?;
    xp_core::epub::decode_href(&mut decoded, combined.bytes()).map_err(|_| Error::Allocation)?;
    drop(combined);
    let mut normalized = Vec::new();
    normalized
        .try_reserve_exact(decoded.len())
        .map_err(|_| Error::Allocation)?;
    xp_core::epub::normalize_href(&mut normalized, &decoded).map_err(|_| Error::Allocation)?;
    drop(decoded);
    Text::copy(&normalized).map_err(|_| Error::Allocation)
}

#[inline(never)]
unsafe fn dimensions(
    book: NonNull<c_void>,
    path: &Text,
    checked: bool,
) -> Result<Option<(u16, u16)>, Error> {
    unsafe extern "C" fn sink(raw: *mut c_void, data: *const u8, length: usize) -> u8 {
        let bytes = if length == 0 {
            &[]
        } else {
            unsafe { core::slice::from_raw_parts(data, length) }
        };
        (unsafe { (&mut *raw.cast::<Probe>()).write(bytes) } == length).into()
    }
    let mut probe = Probe::default();
    // A short probe write is the existing intentional early-stop path.
    let context = (&mut probe as *mut Probe).cast();
    if checked {
        unsafe {
            queries::checked_image_stream(book.as_ptr(), path.bytes(), 1024, true, sink, context)
        }
        .map_err(|()| Error::Allocation)?;
    } else {
        unsafe { queries::stream(book.as_ptr(), path.wire(), 1024, 1, sink, context) };
    }
    Ok(probe
        .dimensions()
        .map(|(width, height)| (width as u16, height as u16)))
}

// Opening for write truncates a previous extraction. Wait for the stream to acquire its scratch.
unsafe fn checked_extract(
    book: NonNull<c_void>,
    leaves: &'static XpEpubLeaves,
    physical: &Physical,
    source: &Text,
    path: &Text,
) -> Result<bool, Error> {
    struct Output<'a> {
        file: FileSlot,
        leaves: &'static XpEpubLeaves,
        path: &'a Text,
    }
    impl Output<'_> {
        fn open(&mut self) -> bool {
            self.file.is_open() || self.file.open(self.leaves, self.path, true, c"EHP")
        }
    }
    unsafe extern "C" fn write(raw: *mut c_void, bytes: *const u8, len: usize) -> u8 {
        let out = unsafe { &mut *raw.cast::<Output<'_>>() };
        (out.open() && unsafe { out.file.write(bytes, len) } == len).into()
    }
    let mut out = Output {
        file: FileSlot::new(),
        leaves,
        path,
    };
    let ok = unsafe {
        queries::checked_image_stream(
            book.as_ptr(),
            source.bytes(),
            4096,
            false,
            write,
            (&mut out as *mut Output<'_>).cast(),
        )
    }
    .map_err(|()| Error::Allocation)?;
    let opened = out.open();
    out.file.flush(physical.flush);
    out.file.close();
    Ok(ok && opened)
}

// Each step below returns before the popup is drawn, so its locals are not under that call.
#[inline(never)]
fn cache_path(image_base: &Text, counter: i32, resolved: &Text) -> Result<Text, Error> {
    let extension = resolved
        .bytes()
        .iter()
        .rposition(|&byte| byte == b'.')
        .unwrap_or(resolved.bytes().len());
    let mut cached = Text::default();
    let mut digits = [0; 20];
    cached
        .assign_parts(&[
            image_base.bytes(),
            if counter < 0 { b"-" } else { b"" },
            queries::decimal(u64::from(counter.unsigned_abs()), &mut digits),
            &resolved.bytes()[extension..],
        ])
        .map_err(|_| Error::Allocation)?;
    Ok(cached)
}

#[inline(never)]
unsafe fn extract(
    book: NonNull<c_void>,
    leaves: &'static XpEpubLeaves,
    physical: &Physical,
    resolved: &Text,
    cached: &Text,
    checked: bool,
) -> Result<bool, Error> {
    let mut file = FileSlot::new();
    Ok(if checked {
        unsafe { checked_extract(book, leaves, physical, resolved, cached) }?
    } else if file.open(leaves, cached, true, c"EHP") {
        unsafe extern "C" fn sink(raw: *mut c_void, data: *const u8, length: usize) -> u8 {
            (unsafe { (&mut *raw.cast::<FileSlot>()).write(data, length) } == length).into()
        }
        let extracted = {
            let _loan = FramebufferLoan::new(physical.lend, physical.restore);
            unsafe {
                queries::stream(
                    book.as_ptr(),
                    resolved.wire(),
                    4096,
                    0,
                    sink,
                    (&mut file as *mut FileSlot).cast(),
                ) != 0
            }
        };
        file.flush(physical.flush);
        file.close();
        extracted
    } else {
        false
    })
}

#[inline(never)]
unsafe fn decoded_size(cached: &Text, physical: &Physical, size: &mut (u16, u16)) -> bool {
    let decoder = unsafe { crate::page_render::images::supported(cached.bytes()) };
    for attempt in 0..3 {
        if attempt > 0 {
            unsafe { (physical.delay)(50) };
        }
        if decoder
            && unsafe {
                crate::page_render::images::dimensions(cached.bytes(), &mut size.0, &mut size.1)
                    == 2
            }
        {
            return true;
        }
    }
    false
}

struct Located {
    paths: Paths,
    checked: bool,
    size: Option<(u16, u16)>,
}

/// Find the image file and read its dimensions. None means an unsupported format.
#[inline(never)]
unsafe fn locate(
    book: NonNull<c_void>,
    leaves: &'static XpEpubLeaves,
    physical: &Physical,
    base: &Text,
    image_base: &Text,
    source: &[u8],
    counter: &mut i32,
) -> Result<Option<Located>, Error> {
    log::with_bytes(
        leaves,
        0,
        b"EHP",
        &[b"Found image: src=", source],
        format_args!(""),
    );
    let source = resolve(base, source)?;
    if !unsafe { crate::page_render::images::supported(source.bytes()) } {
        return Ok(None);
    }
    let cache = cache_path(image_base, *counter, &source)?;
    *counter = counter.wrapping_add(1);
    let checked = super::retain_on_shortage(leaves);
    let mut size = unsafe { dimensions(book, &source, checked) }?;
    if size.is_none() {
        let _loan = FramebufferLoan::new(physical.lend, physical.restore);
        size = unsafe { dimensions(book, &source, checked) }?;
    }
    Ok(Some(Located {
        paths: Paths { cache, source },
        checked,
        size,
    }))
}

// The popup draws the open page below this function. The steps before and
// after it have their own frames.
#[allow(clippy::too_many_arguments)] // Borrows disjoint book, path, physical and popup owners.
pub(super) unsafe fn probe(
    book: NonNull<c_void>,
    leaves: &'static XpEpubLeaves,
    physical: &Physical,
    base: &Text,
    image_base: &Text,
    source: &[u8],
    counter: &mut i32,
    shown: &mut bool,
    popup: Option<&dyn Fn()>,
    kept: &UnsafeCell<Paths>,
) -> Result<ImageProbe<()>, Error> {
    let mut found = unsafe { locate(book, leaves, physical, base, image_base, source, counter) };
    if let Ok(Some(Located { size: None, .. })) = &found {
        if let Some(popup) = popup.filter(|_| !*shown) {
            *shown = true;
            popup();
        }
    }
    unsafe { extract_missing(book, leaves, physical, &mut found, kept) }
}

/// Extract an image whose dimensions are still unknown, and report the result.
/// Keep the paths of a usable image.
#[inline(never)]
unsafe fn extract_missing(
    book: NonNull<c_void>,
    leaves: &'static XpEpubLeaves,
    physical: &Physical,
    found: &mut Result<Option<Located>, Error>,
    kept: &UnsafeCell<Paths>,
) -> Result<ImageProbe<()>, Error> {
    let Some(Located {
        paths,
        checked,
        mut size,
    }) = core::mem::replace(found, Ok(None))?
    else {
        return Ok(ImageProbe::Unsupported);
    };
    if size.is_none() {
        let extracted =
            unsafe { extract(book, leaves, physical, &paths.source, &paths.cache, checked) }?;
        if extracted {
            let mut decoded = (0, 0);
            if unsafe { decoded_size(&paths.cache, physical, &mut decoded) } {
                size = Some(decoded);
            }
            let (width, height) = decoded;
            // Failed decoders can still publish their dimensions in the parent.
            if size.is_none() {
                log::message(
                    leaves,
                    1,
                    b"EHP",
                    format_args!("Failed to get image dimensions"),
                );
                unsafe { (leaves.path_remove)(paths.cache.wire()) };
                return Ok(ImageProbe::Failed { width, height });
            }
        } else {
            log::message(leaves, 1, b"EHP", format_args!("Failed to extract image"));
        }
    }
    if let Some((width, height)) = size {
        log::message(
            leaves,
            0,
            b"EHP",
            format_args!("Image dimensions: {}x{}", width as i16, height as i16),
        );
        drop(unsafe { kept.get().replace(paths) });
        Ok(ImageProbe::Ready {
            resource: (),
            width,
            height,
        })
    } else {
        log::message(
            leaves,
            1,
            b"EHP",
            format_args!("Failed to get image dimensions"),
        );
        unsafe { (leaves.path_remove)(paths.cache.wire()) };
        Ok(ImageProbe::Failed {
            width: 0,
            height: 0,
        })
    }
}
