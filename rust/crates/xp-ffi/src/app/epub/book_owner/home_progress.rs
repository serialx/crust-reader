//! Read Home progress without constructing a reader session.
use super::{app_abi, txt, File, Text, XpEpubLeaves};
use crate::app::{epub::session_book, home_books::book_kind};
use core::ptr;
use xp_core::book::{cache_key, residual};

pub(in crate::app) fn load(resources: &'static app_abi::Resources, path: &Text) -> Option<i32> {
    let leaves = crate::app::app()?.epub;
    match book_kind(path.bytes())? {
        app_abi::BOOK_REFLOWABLE => {
            let (cache, identified) = session_book::cache_identity(path, leaves, resources)?;
            if !identified && unsafe { (resources.path_exists)(path.wire()) } == 0 {
                return None;
            }
            let mut data = [0; 10];
            {
                let file = open(leaves, &cache, b"/progress.bin", c"HOME")?;
                let n = file.size() as usize;
                if !matches!(n, 4 | 6 | 10) || !file.read(&mut data[..n]) {
                    return None;
                }
            }
            let spine = u16::from_le_bytes([data[0], data[1]]);
            let sizes = {
                let file = open(leaves, &cache, b"/book.bin", c"BMC")?;
                sizes(&file, spine)?
            };
            if txt::is_text(path.bytes())
                && !txt::validate(path, &cache, sizes[3], resources, leaves)
            {
                return None;
            }
            Some(residual::saved_percent(&data, sizes))
        }
        app_abi::BOOK_XTC => {
            let hash = unsafe { (leaves.native_path_hash)(path.wire()) };
            let mut cache = Text::default();
            cache
                .assign_parts(&[
                    b"/.crosspoint",
                    cache_key::key(hash, true, &mut [0; cache_key::MAX_LEN]),
                ])
                .ok()?;
            let mut data = [0; 4];
            if !open(leaves, &cache, b"/progress.bin", c"HOME")?.read(&mut data) {
                return None;
            }
            let page = u32::from_le_bytes(data);
            let pages = xtc_pages(resources, path.bytes())?;
            match pages {
                0 => None,
                _ if page >= pages => Some(100),
                _ => Some(residual::xtc_progress(true, page, pages).into()),
            }
        }
        _ => None,
    }
}

fn open(
    leaves: &'static XpEpubLeaves,
    cache: &Text,
    suffix: &[u8],
    origin: &'static core::ffi::CStr,
) -> Option<File> {
    let mut name = Text::default();
    name.assign_parts(&[cache.bytes(), suffix]).ok()?;
    File::open(leaves, &name, origin)
}

fn xtc_pages(resources: &app_abi::Resources, path: &[u8]) -> Option<u32> {
    let mut owner = ptr::null_mut();
    let mut leaves = ptr::null();
    // The existing parser envelope keeps its HAL file and inline storage at a
    // stable address from initialization through the final close, even on error.
    unsafe {
        let parser = (resources.xtc_storage)(ptr::null_mut(), &mut owner, &mut leaves);
        if parser.is_null() {
            return None;
        }
        let count = crate::xtc_owner::page_count(owner.cast(), parser, leaves.cast(), path);
        (resources.xtc_storage)(parser, ptr::null_mut(), ptr::null_mut());
        count
    }
}

fn sizes(file: &File, spine: u16) -> Option<[u32; 4]> {
    use crate::book_cache::Op;
    use core::ffi::c_void;
    unsafe extern "C" fn operation(ctx: *mut c_void, op: u32, arg: u32) -> u32 {
        let file = unsafe { &*ctx.cast::<File>() };
        match op {
            x if x == Op::Size as u32 => file.size(),
            x if x == Op::Position as u32 => file
                .handle
                .map_or(0, |h| unsafe { (file.leaves.file_position)(h.as_ptr()) }),
            x if x == Op::Seek as u32 => u32::from(file.seek(arg)),
            _ => 0,
        }
    }
    unsafe extern "C" fn read(ctx: *mut c_void, _: u32, out: *mut u8, n: usize) -> usize {
        unsafe { (&*ctx.cast::<File>()).read_count(core::slice::from_raw_parts_mut(out, n)) }
    }
    // Both callbacks borrow only this open file for the synchronous cache query.
    unsafe {
        crate::book_cache::home_sizes(
            ptr::from_ref(file).cast_mut().cast(),
            operation,
            read,
            spine,
        )
    }
}
