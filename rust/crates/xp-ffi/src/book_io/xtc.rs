//! Run the existing XTC cover transaction directly against the open Rust owner.
use crate::xtc_owner::{abi::*, *};
use core::{ffi::c_void, mem::MaybeUninit, ptr};
use xp_core::{
    book::residual::{directories, Span},
    book_io::{
        txt,
        xtc_cover::{self, Cover, Info},
        xtc_image::{self, Thumbnail},
    },
    xtc::Entry,
};

#[repr(C)]
pub(crate) struct ImageLeaves {
    init: unsafe extern "C" fn(*mut c_void, *const u8, bool, i32),
    finish: unsafe extern "C" fn(*mut c_void),
    directory: unsafe extern "C" fn(*mut c_void, u32, Span) -> bool,
    prepare: unsafe extern "C" fn(*mut c_void, usize, Info, *const Thumbnail) -> *mut u8,
    available: unsafe extern "C" fn(*mut c_void) -> bool,
    read: txt::Read,
    copy_write: txt::Write,
    write: txt::Write,
    yield_now: unsafe extern "C" fn(*mut c_void),
    diagnostic: unsafe extern "C" fn(*mut c_void, u32, usize),
}

struct Image<'a> {
    owner: *mut XpXtcOwnerStorage,
    io: &'a ImageLeaves,
    files: *mut c_void,
    cache: Span,
    oom: Option<&'a mut bool>,
    page: Info,
    plan: Option<Thumbnail>,
    scratch: &'a mut [u8],
    bitmap: usize,
}

extern "C" {
    fn xp_xtc_image_exists(files: *mut c_void) -> bool;
    fn xp_xtc_image_open_source(files: *mut c_void) -> bool;
    fn xp_xtc_image_open_target(files: *mut c_void) -> bool;
    fn xp_xtc_image_open_output(files: *mut c_void) -> bool;
}

impl Drop for Image<'_> {
    fn drop(&mut self) {
        self.scratch = &mut [];
        // SAFETY: init constructed the HAL files in this frame. No scratch or
        // file loan survives the synchronous transaction.
        unsafe { (self.io.finish)(self.files) };
    }
}

impl Cover for Image<'_> {
    fn exists(&mut self) -> bool {
        // SAFETY: files and its borrowed cache path live until drop.
        unsafe { xp_xtc_image_exists(self.files) }
    }

    fn ready(&mut self) -> bool {
        !self.owner.is_null()
    }

    fn has_pages(&mut self) -> bool {
        if !self.ready() {
            return false;
        }
        let mut view = MaybeUninit::uninit();
        // SAFETY: the open owner is lent exclusively through generation. The
        // non-lazy snapshot is filled and consumed before any owner mutation.
        let state = unsafe {
            xp_xtc_owner_view(self.owner, false, view.as_mut_ptr());
            &*view.assume_init().state
        };
        self.page.depth = state.depth.get();
        state.header.get().page_count != 0
    }

    fn setup(&mut self) {
        // SAFETY: the terminated path and all its prefixes remain live until drop.
        unsafe {
            directories(
                self.cache.bytes(),
                self.cache.data.cast_mut().cast(),
                self.io.directory,
            )
        }
    }

    fn first_page(&mut self) -> Option<Info> {
        let mut page = Entry::default();
        // SAFETY: page is disjoint from the open owner, exclusively borrowed here.
        if !self.ready() || !unsafe { xp_xtc_owner_page_info(self.owner, 0, &mut page) } {
            return None;
        }
        self.page.width = page.width;
        self.page.height = page.height;
        Some(self.page)
    }

    fn generate_cover(&mut self) -> bool {
        let oom = self
            .oom
            .as_deref_mut()
            .map_or(ptr::null_mut(), ptr::from_mut);
        let Span { data, len } = self.cache;
        // SAFETY: the nested transaction reborrows the owner and cache synchronously.
        unsafe { xp_xtc_owner_generate(self.owner, self.io, data, len, false, 0, oom) }
    }

    #[inline(never)]
    fn copy(&mut self) -> bool {
        let mut buffer = MaybeUninit::<[u8; 512]>::uninit();
        let files = self.files;
        // SAFETY: source creates the handle pair. Only open the target after success.
        if !unsafe { xp_xtc_image_open_source(files) && xp_xtc_image_open_target(files) } {
            // A failed open still logs the attempted copy and checks existence.
            return true;
        }
        // SAFETY: both handles stay open throughout the copy.
        while unsafe { (self.io.available)(files) } {
            // SAFETY: the read initializes up to 512 bytes, checked before writing.
            let count = unsafe { (self.io.read)(files, buffer.as_mut_ptr().cast(), 512) };
            if !(0..=512).contains(&count) {
                return false;
            }
            // SAFETY: the synchronous write borrows only the initialized prefix.
            unsafe { (self.io.copy_write)(files, buffer.as_ptr().cast(), count as usize) };
        }
        true
    }

    fn prepare(&mut self, bitmap: usize, row: usize, plan: Option<Thumbnail>) -> bool {
        // At most two 65535 x 8192 planes and a 16384-byte padded row.
        let bytes = bitmap + row;
        self.plan = plan;
        self.scratch = &mut [];
        let plan = self.plan.as_ref().map_or(ptr::null(), ptr::from_ref);
        // SAFETY: the native owner copies the plan and lends scratch until finish.
        let pixels = unsafe { (self.io.prepare)(self.files, bytes, self.page, plan) };
        if pixels.is_null() {
            if let Some(flag) = self.oom.as_deref_mut() {
                *flag = true;
            }
            return false;
        }
        self.bitmap = bitmap;
        // SAFETY: a successful prepare lends exactly bytes of zeroed, exclusive storage.
        self.scratch = unsafe { core::slice::from_raw_parts_mut(pixels, bytes) };
        true
    }

    fn load(&mut self) -> bool {
        // SAFETY: prepare lent the entire bitmap followed by the output row.
        self.ready()
            && unsafe {
                xp_xtc_owner_load(self.owner, 0, self.scratch.as_mut_ptr(), self.bitmap) != 0
            }
    }

    fn open_image(&mut self) -> bool {
        // SAFETY: this transaction owns a live ImageFiles.
        unsafe { xp_xtc_image_open_output(self.files) }
    }

    fn render(&mut self) {
        let Info {
            width,
            height,
            depth,
        } = self.page;
        let (pixels, row) = self.scratch.split_at_mut(self.bitmap);
        let write = |bytes: &[u8]| {
            // SAFETY: open_image succeeded. The write borrows bytes synchronously.
            unsafe { (self.io.write)(self.files, bytes.as_ptr(), bytes.len()) };
        };
        if let Some(plan) = self.plan {
            let yield_now = || {
                // SAFETY: files remain live for the entire thumbnail operation.
                unsafe { (self.io.yield_now)(self.files) }
            };
            xtc_image::thumb(pixels, width, height, depth, plan, row, write, yield_now);
        } else {
            xtc_image::cover(pixels, width, height, depth, row, write);
        }
    }

    fn log(&mut self, event: u32, bytes: usize) {
        // SAFETY: diagnostic only reads the live path and copied plan.
        unsafe { (self.io.diagnostic)(self.files, event, bytes) }
    }
}

/// # Safety
/// Owner is null or open and exclusively lent for the transaction. Cache is
/// NUL terminated, oom is null or writable. Native leaves retain only the
/// cache pointer until finish and lend initialized scratch for that interval.
#[inline(never)]
#[no_mangle]
pub unsafe extern "C" fn xp_xtc_owner_generate(
    owner: *mut XpXtcOwnerStorage,
    io: &ImageLeaves,
    cache: *const u8,
    len: usize,
    thumb: bool,
    height: i32,
    oom: *mut bool,
) -> bool {
    let cache = Span { data: cache, len };
    // Xtc.cpp checks size and alignment, including the larger host file objects.
    const WORDS: usize = if size_of::<usize>() == 4 { 16 } else { 40 };
    let mut storage = MaybeUninit::<[usize; WORDS]>::uninit();
    let files = storage.as_mut_ptr().cast();
    // SAFETY: storage and the optional caller-owned flag are exclusively
    // lent at these addresses until Image::drop.
    let oom = unsafe {
        (io.init)(files, cache.data, thumb, height);
        oom.as_mut()
    };
    let mut image = Image {
        owner,
        io,
        files,
        cache,
        oom,
        page: Info {
            width: 0,
            height: 0,
            depth: 0,
        },
        plan: None,
        scratch: &mut [],
        bitmap: 0,
    };
    xtc_cover::generate(&mut image, thumb, height)
}
