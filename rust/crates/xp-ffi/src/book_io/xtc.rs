//! Run the existing XTC cover transaction directly against the open Rust owner.
use super::{xp_book_copy_available, xp_book_xtc_image};
use crate::xtc_owner::{abi::*, *};
use core::{ffi::c_void, mem::MaybeUninit, ptr};
use xp_core::{
    book::{
        residual::{directories, Span},
        residual_abi::*,
    },
    book_io::{
        txt,
        xtc_cover::{generate, Info, Services},
        xtc_image::{Thumbnail, Yield},
    },
    xtc::Entry,
};

#[repr(C)]
pub(crate) struct ImageLeaves {
    init: unsafe extern "C" fn(*mut c_void, *const u8, bool, i32),
    finish: unsafe extern "C" fn(*mut c_void),
    file: unsafe extern "C" fn(*mut c_void, u32) -> bool,
    directory: unsafe extern "C" fn(*mut c_void, u32, Span) -> bool,
    prepare: unsafe extern "C" fn(*mut c_void, usize, Info, *const Thumbnail) -> *mut u8,
    available: unsafe extern "C" fn(*mut c_void) -> bool,
    read: txt::Read,
    copy_write: txt::Write,
    write: txt::Write,
    yield_now: Yield,
    diagnostic: unsafe extern "C" fn(*mut c_void, u32, usize),
}

struct Image<'a> {
    owner: *mut XpXtcOwnerStorage,
    io: &'a ImageLeaves,
    files: *mut c_void,
    cache: Span,
    oom: *mut bool,
    page: Info,
    plan: Option<Thumbnail>,
    pixels: *mut u8,
    bitmap: usize,
    row: usize,
}

#[inline(never)]
unsafe fn copy(image: &Image<'_>) -> bool {
    let mut buffer = MaybeUninit::<[u8; 512]>::uninit();
    xp_book_copy_available(
        buffer.as_mut_ptr().cast(),
        512,
        image.files,
        Some(image.io.available),
        Some(image.io.read),
        Some(image.io.copy_write),
    )
}

unsafe extern "C" fn call(ctx: *mut c_void, op: u32) -> usize {
    let image = &mut *ctx.cast::<Image>();
    let owner = image.owner;
    let io = image.io;
    match op {
        XP_BOOK_XTC_EXISTS
        | XP_BOOK_XTC_OPEN_SOURCE
        | XP_BOOK_XTC_OPEN_TARGET
        | XP_BOOK_XTC_OPEN_IMAGE => (io.file)(image.files, op) as usize,
        XP_BOOK_XTC_READY => (!owner.is_null()) as usize,
        XP_BOOK_XTC_PAGES => {
            let mut view = MaybeUninit::uninit();
            xp_xtc_owner_view(owner, false, view.as_mut_ptr());
            let state = &*view.assume_init().state;
            image.page.depth = state.depth.get();
            state.header.get().page_count.into()
        }
        XP_BOOK_XTC_SETUP => {
            directories(
                image.cache.bytes(),
                image.cache.data.cast_mut().cast(),
                io.directory,
            );
            1
        }
        XP_BOOK_XTC_FIRST => {
            let mut page = Entry::default();
            if !xp_xtc_owner_page_info(owner, 0, &mut page) {
                return 0;
            }
            image.page.width = page.width;
            image.page.height = page.height;
            1
        }
        XP_BOOK_XTC_GENERATE_COVER => xp_xtc_owner_generate(
            owner,
            io,
            image.cache.data,
            image.cache.len,
            false,
            0,
            image.oom,
        ) as usize,
        XP_BOOK_XTC_COPY => copy(image) as usize,
        XP_BOOK_XTC_LOAD => xp_xtc_owner_load(owner, 0, image.pixels, image.bitmap),
        XP_BOOK_XTC_RENDER => {
            let page = image.page;
            xp_book_xtc_image(
                image.pixels,
                image.bitmap,
                page.width,
                page.height,
                page.depth,
                image.pixels.add(image.bitmap),
                image.row,
                image.plan.as_ref().map_or(ptr::null(), ptr::from_ref),
                image.files,
                Some(io.write),
                Some(io.yield_now),
            );
            1
        }
        _ => 0,
    }
}

unsafe extern "C" fn info(ctx: *mut c_void) -> Info {
    (*ctx.cast::<Image>()).page
}

unsafe extern "C" fn prepare(
    ctx: *mut c_void,
    bitmap: usize,
    row: usize,
    plan: *const Thumbnail,
) -> bool {
    let image = &mut *ctx.cast::<Image>();
    image.plan = plan.as_ref().copied();
    image.bitmap = bitmap;
    image.row = row;
    image.pixels = (image.io.prepare)(image.files, bitmap + row, image.page, plan);
    if image.pixels.is_null() {
        if !image.oom.is_null() {
            *image.oom = true;
        }
        return false;
    }
    true
}

unsafe extern "C" fn diagnostic(ctx: *mut c_void, event: u32, bytes: usize) {
    let image = &*ctx.cast::<Image>();
    (image.io.diagnostic)(image.files, event, bytes);
}

/// # Safety
/// Owner is null or open and exclusively lent for the transaction. Cache is
/// NUL terminated, oom is null or writable. Native leaves retain only the
/// cache pointer until finish and lend initialized scratch for that interval.
#[no_mangle]
pub(crate) unsafe extern "C" fn xp_xtc_owner_generate(
    owner: *mut XpXtcOwnerStorage,
    io: &ImageLeaves,
    cache: *const u8,
    len: usize,
    thumb: bool,
    height: i32,
    oom: *mut bool,
) -> bool {
    // See ImageFiles size/alignment checks in Xtc.cpp. A no-scale thumbnail
    // finishes the nested cover (and closes its file) before opening the copy.
    const WORDS: usize = if size_of::<usize>() == 4 { 16 } else { 40 };
    let mut files = MaybeUninit::<[usize; WORDS]>::uninit();
    let files = files.as_mut_ptr().cast();
    (io.init)(files, cache, thumb, height);
    let mut image = Image {
        owner,
        io,
        files,
        cache: Span { data: cache, len },
        oom,
        page: Info {
            width: 0,
            height: 0,
            depth: 0,
        },
        plan: None,
        pixels: ptr::null_mut(),
        bitmap: 0,
        row: 0,
    };
    let services = Services {
        ctx: ptr::from_mut(&mut image).cast(),
        call,
        info,
        prepare,
        diagnostic: Some(diagnostic),
    };
    let saved = generate(&services, thumb, height);
    (io.finish)(files);
    saved
}
