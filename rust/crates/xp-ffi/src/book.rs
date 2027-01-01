use xp_core::book;
#[cfg(not(crust_shipping))]
use xp_core::book::Services;

#[cfg(not(crust_shipping))]
#[no_mangle]
pub extern "C" fn xp_book_epub_key(
    hash: u64,
    output: Option<&mut [u8; book::cache_key::MAX_LEN]>,
) -> usize {
    let Some(out) = output else { return 0 };
    let len = book::cache_key::key(hash, false, out).len();
    out.copy_within(book::cache_key::MAX_LEN - len.., 0);
    len
}

#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_book_load(
    services: *const Services,
    build_if_missing: u8,
    skip_css: u8,
) -> u8 {
    let Some(services) = services.as_ref() else {
        return 0;
    };
    book::load(services, build_if_missing != 0, skip_css != 0) as u8
}

#[cfg(not(crust_shipping))]
#[no_mangle]
pub extern "C" fn xp_book_progress(
    book_size: usize,
    previous: usize,
    current: usize,
    fraction: f32,
) -> f32 {
    book::progress(book_size, previous, current, fraction)
}
#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_book_css_observe(
    entries: *mut book::css::CssEntry,
    count: usize,
    path: book::css::Span,
    crc: u32,
    compressed: u32,
    ctx: *mut core::ffi::c_void,
    get_path: Option<book::css::CssPath>,
) {
    let Some(get_path) = get_path else {
        return;
    };
    if entries.is_null()
        || count > isize::MAX as usize / core::mem::size_of::<book::css::CssEntry>()
        || path.data.is_null()
        || path.len > isize::MAX as usize
    {
        return;
    }
    book::css::css_observe(
        core::slice::from_raw_parts_mut(entries, count),
        core::slice::from_raw_parts(path.data, path.len),
        crc,
        compressed,
        ctx,
        get_path,
    );
}

#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_book_read_bytes(
    services: *const book::io::Services,
    empty: u8,
    size: *mut usize,
    trailing: u8,
) -> *mut u8 {
    let Some(services) = services.as_ref() else {
        return core::ptr::null_mut();
    };
    book::io::bytes(services, empty != 0, size, trailing != 0)
}
#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_book_read_stream(
    services: *const book::io::Services,
    empty: u8,
    chunk: usize,
    early: u8,
) -> u8 {
    let Some(services) = services.as_ref() else {
        return 0;
    };
    book::io::stream(services, empty != 0, chunk, early != 0) as u8
}
#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_book_item_size(
    services: *const book::io::Services,
    size: *mut usize,
) -> u8 {
    let Some(services) = services.as_ref() else {
        return 0;
    };
    book::io::size(services, size) as u8
}
#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_book_extract(services: *const book::io::Services) -> u8 {
    let Some(services) = services.as_ref() else {
        return 0;
    };
    book::io::extract(services) as u8
}
#[cfg(not(crust_shipping))]
mod legacy_cover {
    use core::ffi::c_void;
    use xp_core::book::{cover, css::Span};

    #[repr(C)]
    pub struct Services {
        pub ctx: *mut c_void,
        pub operation: unsafe extern "C" fn(*mut c_void, u32, u32) -> u8,
        pub href: unsafe extern "C" fn(*mut c_void) -> Span,
        pub convert: unsafe extern "C" fn(*mut c_void, u32, u8, i32, i32) -> u8,
        pub diagnostic: Option<unsafe extern "C" fn(*mut c_void, u32, u32)>,
    }
    #[repr(C)]
    pub struct GifExtractServices {
        pub ctx: *mut c_void,
        pub operation: unsafe extern "C" fn(*mut c_void, u32) -> u8,
        pub diagnostic: Option<unsafe extern "C" fn(*mut c_void, u32)>,
    }

    // Only the synchronous entries below lend these tables and their contexts.
    struct Legacy<'a, T>(&'a T);
    impl Legacy<'_, Services> {
        fn href_span(&mut self) -> Span {
            // SAFETY: The source context stays live through both href queries.
            unsafe { (self.0.href)(self.0.ctx) }
        }
    }
    impl cover::Cover for Legacy<'_, Services> {
        fn call(&mut self, op: cover::Operation, argument: u32) -> bool {
            // SAFETY: The caller keeps the context live for each operation.
            unsafe { (self.0.operation)(self.0.ctx, op as u32, argument) != 0 }
        }
        fn log(&mut self, event: cover::Diagnostic, argument: u32) {
            if let Some(log) = self.0.diagnostic {
                // SAFETY: The optional sink borrows the same live context.
                unsafe { log(self.0.ctx, event as u32, argument) };
            }
        }
        fn href_len(&mut self) -> usize {
            self.href_span().len
        }
        fn href(&mut self) -> Option<&[u8]> {
            let href = self.href_span();
            if href.data.is_null() || href.len > isize::MAX as usize {
                return None;
            }
            // SAFETY: The returned bytes are readable until the next operation.
            Some(unsafe { core::slice::from_raw_parts(href.data, href.len) })
        }
        fn convert_image(&mut self, kind: u32, thumb: bool, width: i32, height: i32) -> bool {
            // SAFETY: The caller lends the open files for the conversion.
            unsafe { (self.0.convert)(self.0.ctx, kind, thumb as u8, width, height) != 0 }
        }
    }
    impl cover::GifExtract for Legacy<'_, GifExtractServices> {
        fn call(&mut self, operation: cover::GifOperation) -> bool {
            // SAFETY: The caller lends the extraction context through cleanup.
            unsafe { (self.0.operation)(self.0.ctx, operation as u32) != 0 }
        }
        fn log(&mut self, event: cover::GifDiagnostic) {
            if let Some(log) = self.0.diagnostic {
                // SAFETY: The optional sink borrows the same live context.
                unsafe { log(self.0.ctx, event as u32) };
            }
        }
    }
    #[no_mangle]
    pub unsafe extern "C" fn xp_book_cover(
        services: *const Services,
        mode: u32,
        height: i32,
    ) -> u8 {
        let Some(services) = services.as_ref() else {
            return 0;
        };
        cover::generate(&mut Legacy(services), mode, height) as u8
    }
    #[no_mangle]
    pub unsafe extern "C" fn xp_book_gif_extract(services: *const GifExtractServices) -> u8 {
        let Some(services) = services.as_ref() else {
            return 0;
        };
        cover::extract_gif(&mut Legacy(services)) as u8
    }
}

#[cfg(feature = "app-test")]
#[no_mangle]
/// # Safety
/// The native oracle lends the service table and its callback context for this call.
pub unsafe extern "C" fn xp_book_read_metadata(
    services: *const book::metadata::Services,
    from_source: bool,
) -> u8 {
    let Some(services) = services.as_ref() else {
        return 0;
    };
    if from_source {
        book::metadata::source(services) as u8
    } else {
        book::metadata::metadata(services) as u8
    }
}

#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_book_sync_metadata(services: *const book::metadata::Services) -> u8 {
    let Some(services) = services.as_ref() else {
        return 0;
    };
    book::metadata::sync(services) as u8
}

#[no_mangle]
pub unsafe extern "C" fn xp_book_clear_cache(services: *const book::metadata::Services) -> u8 {
    let Some(services) = services.as_ref() else {
        return 0;
    };
    book::metadata::clear_cache(services) as u8
}

#[cfg(not(crust_shipping))]
#[no_mangle]
pub unsafe extern "C" fn xp_book_setup_cache(services: *const book::metadata::Services) {
    if let Some(services) = services.as_ref() {
        book::metadata::setup_cache(services);
    }
}
