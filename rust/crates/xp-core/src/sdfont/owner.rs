#![allow(unsafe_code)]
//! Stable SD face storage over the streaming loader and resident pool.
use super::{
    io,
    parser::{Allocator, IntervalRegistry, ParsedFont},
};
use crate::{font::raw::Advance, sdfont::pool};
use core::{
    cell::Cell,
    ffi::{c_void, CStr},
    marker::PhantomData,
    mem::{self, ManuallyDrop, MaybeUninit},
    pin::Pin,
    ptr::{self, NonNull},
};

#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq)]
enum ScreenAccess {
    Normal,
    Resident,
    Measure,
}

#[repr(C)]
struct Face<'a> {
    parsed: MaybeUninit<ParsedFont<'a>>,
    path: [u8; 128],
    overflow: [pool::Overflow; 8],
    overflow_count: Cell<u32>,
    overflow_next: Cell<u32>,
    advances: [*mut Advance; 4],
    advance_sizes: [u32; 4],
    advance_capacities: [u32; 4],
    stats: pool::Stats,
    file_size: u32,
    records: Option<NonNull<FirstPageRecords>>,
    free_owner: MaybeUninit<unsafe extern "C" fn(*mut u8, usize)>,
    generation: *const core::sync::atomic::AtomicU32,
    loaded: bool,
    corrupt_logged: u8,
    screen_access: ScreenAccess,
    screen_missed: bool,
}
#[repr(C)]
struct Record {
    offset: u32,
    bytes: [u8; 16],
}

// Absolute offsets distinguish records from all styles in the same face.
#[repr(C)]
pub struct FirstPageRecords {
    entries: [MaybeUninit<Record>; 160],
    len: u8,
    pub seek_after_hit: bool,
    files: bool,
    next: u8,
}

const _: () = assert!(mem::size_of::<FirstPageRecords>() == 3204);

impl FirstPageRecords {
    /// # Safety
    /// Initialize an aligned, uninitialized table in its final allocation.
    pub unsafe fn initialize(records: *mut Self, files: bool) {
        ptr::addr_of_mut!((*records).len).write(0);
        ptr::addr_of_mut!((*records).next).write(0);
        ptr::addr_of_mut!((*records).files).write(files);
        ptr::addr_of_mut!((*records).seek_after_hit).write(false);
    }
    // Files measures rows in sequence. Keep the current row across repeated width probes.
    #[optimize(speed)]
    fn find(&self, offset: u32) -> Option<&Record> {
        self.entries[..usize::from(self.len)]
            .iter()
            .map(|slot| unsafe { slot.assume_init_ref() })
            .find(|r| r.offset == offset)
    }
    pub fn metric(&self, offset: u32) -> Option<*const crate::font::raw::Glyph> {
        self.find(offset).map(|r| r.bytes.as_ptr().cast())
    }
    pub fn insert_metric(
        &mut self,
        offset: u32,
        bytes: [u8; 16],
    ) -> *const crate::font::raw::Glyph {
        let i = usize::from(self.next);
        self.next = ((i + 1) % self.entries.len()) as u8;
        self.len = self.len.max(i as u8 + 1);
        self.entries[i]
            .write(Record { offset, bytes })
            .bytes
            .as_ptr()
            .cast()
    }

    pub fn remember(&mut self, offset: u32, bytes: [u8; 16]) {
        if let Some(slot) = self.entries.get_mut(usize::from(self.len)) {
            slot.write(Record { offset, bytes });
            self.len += 1;
        }
    }

    pub fn get(&self, offset: u32) -> Option<[u8; 16]> {
        self.find(offset).map(|r| r.bytes)
    }
}

// Keep the native allocation request until the switch separately measures shrinkage.
const OWNER_BYTES: usize = if mem::size_of::<Face<'_>>() > 484 {
    mem::size_of::<Face<'_>>()
} else {
    484
};
const _: () = assert!(!cfg!(target_pointer_width = "32") || mem::size_of::<Face<'_>>() <= 484);

#[repr(transparent)]
pub struct FaceOwner<'a> {
    face: NonNull<Face<'a>>,
    registry: PhantomData<&'a IntervalRegistry>,
}
impl<'a> FaceOwner<'a> {
    /// # Safety
    /// Allocator and serialized registry follow ParsedFont's contract. The styles
    /// allocator also accepts OWNER_BYTES and alignment of Face. No loan survives
    /// a mutation or drop; unregister the face before dropping its sole owner.
    pub unsafe fn load<P: io::Physical>(
        path: &CStr,
        files: Pin<&mut io::Files<P>>,
        allocator: Allocator,
        shared: &'a IntervalRegistry,
    ) -> Option<Self> {
        Self::reserve(path, &allocator)?.read(files, allocator, shared)
    }
    /// Allocate the face and keep its path. The caller's path buffer can end
    /// before the file opens.
    /// # Safety
    /// The allocator follows load's contract.
    pub unsafe fn reserve(path: &CStr, allocator: &Allocator) -> Option<Self> {
        let face = NonNull::new((allocator.styles)(OWNER_BYTES).cast::<Face<'a>>())?;
        // Non-zero-valid members are explicitly uninitialized here.
        ptr::write_bytes(face.as_ptr(), 0, 1);
        ptr::addr_of_mut!((*face.as_ptr()).free_owner)
            .write(MaybeUninit::new(allocator.free_styles));
        let owner = Self {
            face,
            registry: PhantomData,
        };
        let path_bytes = path.to_bytes();
        if path_bytes.len() >= 128 {
            return None;
        }
        ptr::copy_nonoverlapping(
            path_bytes.as_ptr(),
            ptr::addr_of_mut!((*face.as_ptr()).path).cast(),
            path_bytes.len(),
        );
        Some(owner)
    }
    /// Open and parse the file of a reserved face.
    /// # Safety
    /// load's contract applies. The allocator is the one that reserved the face.
    pub unsafe fn read<P: io::Physical>(
        mut self,
        mut files: Pin<&mut io::Files<P>>,
        allocator: Allocator,
        shared: &'a IntervalRegistry,
    ) -> Option<Self> {
        let mut reader = files.as_mut().reader(self.path())?;
        let size = reader.size;
        let parsed = ParsedFont::load(&mut reader, allocator, shared)?;
        let data = self.face.as_mut();
        data.parsed.write(parsed);
        data.file_size = size;
        data.loaded = true;
        Some(self)
    }
    pub fn parsed(&self) -> &ParsedFont<'a> {
        unsafe { self.face.as_ref().parsed.assume_init_ref() }
    }
    /// # Safety
    /// The caller lends the leading field of its pinned Files workspace until
    /// take_file_records. No page capture or face destruction can overlap it.
    pub unsafe fn lend_file_records(&mut self, records: NonNull<FirstPageRecords>) {
        debug_assert!(self.records().is_none());
        self.face.as_mut().records = Some(records);
    }
    pub fn take_file_records(&mut self) -> Option<NonNull<FirstPageRecords>> {
        let records = self.file_records()?;
        unsafe {
            self.face.as_mut().records = None;
        }
        Some(records)
    }
    pub fn file_records(&self) -> Option<NonNull<FirstPageRecords>> {
        self.records().filter(|r| unsafe { r.as_ref().files })
    }
    pub fn begin_first_page_records(&mut self) {
        if self.records().is_some() {
            return;
        }
        unsafe {
            let bytes = (self.parsed().allocator.styles)(mem::size_of::<FirstPageRecords>());
            let Some(records) = NonNull::new(bytes.cast::<FirstPageRecords>()) else {
                return;
            };
            FirstPageRecords::initialize(records.as_ptr(), false);
            self.face.as_mut().records = Some(records);
        }
    }

    pub fn records(&self) -> Option<NonNull<FirstPageRecords>> {
        unsafe { self.face.as_ref().records }
    }

    pub fn end_first_page_records(&mut self) {
        if self.file_records().is_some() {
            return;
        }
        if let Some(records) = unsafe { self.face.as_mut() }.records.take() {
            unsafe {
                (self.parsed().allocator.free_styles)(
                    records.as_ptr().cast(),
                    mem::size_of::<FirstPageRecords>(),
                )
            };
        }
    }

    pub fn path(&self) -> &CStr {
        unsafe { CStr::from_ptr(self.face.as_ref().path.as_ptr().cast()) }
    }
    pub fn address(&self) -> *const c_void {
        self.face.as_ptr().cast()
    }
    /// # Safety
    /// Handler calls are serialized with the owner; generation outlives the face.
    /// A context is borrowed only until the next pool mutation or face removal.
    pub unsafe fn bind(
        &mut self,
        generation: *const core::sync::atomic::AtomicU32,
        miss: unsafe extern "C" fn(*mut c_void, u32) -> *const crate::font::raw::Glyph,
    ) {
        self.face.as_mut().generation = generation;
        self.invalidate();
        for style in 0..4 {
            if self.parsed().slots[style] == 0 {
                continue;
            }
            let parsed = self.face.as_mut().parsed.assume_init_mut();
            let resident = parsed.styles.add(usize::from(parsed.slots[style] - 1));
            ptr::addr_of_mut!((*resident).stub.glyph_miss_handler).write(Some(miss));
            // Four-byte alignment leaves the style bits free without losing provenance.
            ptr::addr_of_mut!((*resident).stub.glyph_miss_ctx).write(
                self.face
                    .as_ptr()
                    .cast::<c_void>()
                    .map_addr(|address| address | style),
            );
            ptr::addr_of_mut!((*resident).stub.coverage_handler).write(Some(coverage));
            ptr::addr_of_mut!((*resident).font).write(ptr::addr_of!((*resident).stub));
        }
    }
    /// # Safety
    /// Context came from bind and its owning face is live and exclusively lent.
    /// The returned wrapper is a loan: it must never be taken out of ManuallyDrop.
    pub unsafe fn from_context(context: *mut c_void) -> (ManuallyDrop<Self>, usize) {
        (
            ManuallyDrop::new(Self {
                face: NonNull::new_unchecked(context.map_addr(|address| address & !3).cast()),
                registry: PhantomData,
            }),
            context.addr() & 3,
        )
    }
    pub fn invalidate(&self) {
        unsafe {
            if let Some(generation) = self.face.as_ref().generation.as_ref() {
                use core::sync::atomic::Ordering::Relaxed;
                generation.store(generation.load(Relaxed).wrapping_add(1), Relaxed);
            }
        }
    }
    /// During simple-screen replay an SD miss may only consult resident coverage.
    pub fn screen_replay(&self) -> bool {
        unsafe { self.face.as_ref().screen_access != ScreenAccess::Normal }
    }
    pub fn allow_metric_reads(&mut self) {
        unsafe { self.face.as_mut().screen_access = ScreenAccess::Measure };
    }
    // A failed allocation must not retry for every character.
    pub fn take_metric_request(&mut self) -> bool {
        let face = unsafe { self.face.as_mut() };
        if face.screen_access != ScreenAccess::Measure {
            return false;
        }
        face.screen_access = ScreenAccess::Resident;
        true
    }
    pub fn set_screen_replay(&mut self, active: bool) -> bool {
        let face = unsafe { self.face.as_mut() };
        let valid = !face.screen_missed;
        face.screen_access = if active {
            ScreenAccess::Resident
        } else {
            ScreenAccess::Normal
        };
        face.screen_missed = false;
        valid
    }
    pub fn note_screen_miss(&mut self, style: usize, cp: u32) {
        let missing =
            unsafe { self.with_cache(&unused_services(), |cache| cache.coverage(style, cp)) };
        if missing {
            unsafe { self.face.as_mut().screen_missed = true };
        }
    }
    pub fn valid_metric(&self, style: usize, bytes: &[u8; 16]) -> bool {
        let glyph = unsafe {
            bytes
                .as_ptr()
                .cast::<crate::font::raw::Glyph>()
                .read_unaligned()
        };
        self.parsed()
            .style(style as u8)
            .is_some_and(|s| s.valid_glyph(&glyph, unsafe { self.face.as_ref().file_size }))
    }
    pub fn metric_offset(&self, style: usize, cp: u32) -> Option<u32> {
        let s = self.parsed().style(style as u8)?;
        s.offsets[1].checked_add(unsafe { s.index(cp) }?.checked_mul(16)?)
    }
    // A blank space is a complete glyph without a bitmap. Use only a vacant
    // overflow slot so measurement cannot evict a glyph borrowed by layout.
    pub fn admit_space(&mut self, style: usize, glyph: crate::font::raw::Glyph) {
        if glyph.data_length != 0 || self.resident_overflow(style, 32).is_some() {
            return;
        }
        let face = unsafe { self.face.as_mut() };
        if face.overflow_count.get() as usize == face.overflow.len() {
            return;
        }
        face.overflow[face.overflow_count.get() as usize] = pool::Overflow {
            glyph,
            bitmap: ptr::null_mut(),
            codepoint: 32,
            style: style as u8,
        };
        face.overflow_count.set(face.overflow_count.get() + 1);
        face.overflow_next
            .set(face.overflow_count.get() % face.overflow.len() as u32);
    }
    #[optimize(speed)]
    pub fn resident_overflow(&self, style: usize, cp: u32) -> Option<&crate::font::raw::Glyph> {
        let face = unsafe { self.face.as_ref() };
        face.overflow[..face.overflow_count.get() as usize]
            .iter()
            .find(|entry| {
                usize::from(entry.style) == style
                    && entry.codepoint == cp
                    && (entry.glyph.data_length == 0 || !entry.bitmap.is_null())
            })
            .map(|entry| &entry.glyph)
    }

    /// The mini can retain an allocation after a metadata-only rebuild.
    /// Only bitmap_used bytes of a completed pixel load are initialized.
    pub fn screen_bitmap_len(
        &self,
        style: usize,
        font: *const crate::font::raw::FontData,
    ) -> Option<u32> {
        let s = self.parsed().style(style as u8)?;
        if ptr::eq(font, &s.stub) {
            return Some(0);
        }
        (ptr::eq(font, &s.mini)
            && !s.metadata_only
            && s.bitmap_used <= s.bitmap_capacity
            && (s.bitmap_used == 0 || !s.mini_bitmap.is_null()))
        .then_some(s.bitmap_used)
    }

    /// # Safety
    /// The glyph belongs to the serialized, borrowed font or its overflow cache.
    pub unsafe fn screen_glyph_bitmap(
        &self,
        style: usize,
        font: *const crate::font::raw::FontData,
        glyph: *const crate::font::raw::Glyph,
    ) -> Option<*const u8> {
        let face = self.face.as_ref();
        if let Some(entry) = face.overflow[..face.overflow_count.get() as usize]
            .iter()
            .find(|e| ptr::eq(&e.glyph, glyph))
        {
            return (entry.glyph.data_length == 0 || !entry.bitmap.is_null())
                .then_some(entry.bitmap);
        }
        let used = self.screen_bitmap_len(style, font)?;
        if (*glyph).data_length == 0 {
            return Some(ptr::null());
        }
        let end = (*glyph)
            .data_offset
            .checked_add(u32::from((*glyph).data_length))?;
        (end <= used).then(|| (*font).bitmap.add((*glyph).data_offset as usize))
    }

    /// The cache owns the glyph records and the separate, initialized bitmap range.
    /// A metadata-only mini can retain an allocation from an earlier full mini.
    pub fn contains_screen_pixels(&self, style: usize, text: &[u8]) -> bool {
        let Some(s) = self.parsed().style(style as u8) else {
            return false;
        };
        let font = unsafe { crate::font::Font::new(&*s.font) };
        let covered = |cp| {
            if let Some(i) = font.glyph_index(cp) {
                if i >= s.glyph_count as usize {
                    return false;
                }
                let Some(used) = self.screen_bitmap_len(style, s.font) else {
                    return false;
                };
                let glyph = unsafe { &*s.mini_glyphs.add(i) };
                return glyph.data_length == 0
                    || glyph
                        .data_offset
                        .checked_add(u32::from(glyph.data_length))
                        .is_some_and(|end| end <= used);
            }
            (unsafe { s.index(cp).is_none() }) || self.resident_overflow(style, cp).is_some()
        };
        let mut pos = 0;
        while let Some(cp) = crate::utf8::next(text, &mut pos) {
            if !covered(cp) {
                return false;
            }
            let joined = font.apply_ligatures(cp, text, &mut pos);
            if joined != cp && !covered(joined) {
                return false;
            }
        }
        true
    }
    pub fn report_corrupt(&mut self) -> (bool, bool) {
        let count = unsafe { &mut *ptr::addr_of_mut!((*self.face.as_ptr()).corrupt_logged) };
        if *count >= 3 {
            return (false, false);
        }
        let first = *count == 0;
        *count += 1;
        (first, true)
    }
    /// # Safety
    /// Family and source loans end before any subsequent face/cache mutation.
    #[optimize(speed)]
    pub unsafe fn metric_view(&mut self, family: &mut crate::textm::native::Family) {
        let resolved = self.with_cache(&unused_services(), |cache| {
            core::array::from_fn::<_, 4, _>(|style| cache.resolve(style))
        });
        let face = self.face.as_ref();
        family.sd = 1;
        family.advance_table = u8::from(face.advance_sizes.iter().any(|&size| size != 0));
        for (style, resolved) in resolved.into_iter().enumerate() {
            family.resolved[style] = resolved as u8;
            let Some(s) = self.parsed().style(resolved as u8) else {
                continue;
            };
            family.styles[style] = crate::font::SdView {
                data: s.font,
                advances: face.advances[resolved],
                advance_count: face.advance_sizes[resolved],
                full_intervals: s.full_intervals,
                bmp_intervals: if s.intervals_are_bmp16 {
                    s.bmp_intervals
                } else {
                    ptr::null()
                },
                coverage_count: s.header.interval_count,
            };
        }
    }
    /// # Safety
    /// Font belongs to this face; the returned bitmap/source loan is synchronous.
    pub unsafe fn bitmap_view(
        &self,
        font: *const crate::font::raw::FontData,
        source: &mut crate::glyph::BitmapSource,
    ) {
        let face = self.face.as_ref();
        source.overflow_first = ptr::addr_of!(face.overflow[0].glyph);
        source.overflow_stride = mem::size_of::<pool::Overflow>() as u32;
        source.overflow_count = face.overflow_count.get();
        for style in 0..4 {
            let Some(s) = self.parsed().style(style) else {
                continue;
            };
            if ptr::eq(font, ptr::addr_of!(s.mini)) {
                source.glyph_count = s.glyph_count;
                source.bitmap_len = s.bitmap_capacity;
                break;
            }
        }
    }
    /// # Safety
    /// Glyph and font are synchronous loans from this live face.
    pub unsafe fn bitmap(
        &self,
        font: *const crate::font::raw::FontData,
        glyph: *const crate::font::raw::Glyph,
    ) -> *const u8 {
        let face = self.face.as_ref();
        for entry in &face.overflow[..face.overflow_count.get() as usize] {
            if ptr::eq(ptr::addr_of!(entry.glyph), glyph) {
                return entry.bitmap;
            }
        }
        if (*font).bitmap.is_null() {
            return ptr::null();
        }
        (*font).bitmap.add((*glyph).data_offset as usize)
    }
    pub fn font_slot(&self, style: u8) -> *const *const crate::font::raw::FontData {
        if style >= 4 {
            return ptr::null();
        }
        unsafe {
            let parsed = (*self.face.as_ptr()).parsed.as_ptr();
            let slot = ptr::addr_of!((*parsed).slots)
                .cast::<u8>()
                .add(usize::from(style))
                .read();
            if slot == 0 {
                return ptr::null();
            }
            // Retain allocation provenance across later Resident mutations.
            ptr::addr_of!((*(*parsed).styles.add(usize::from(slot - 1))).font)
        }
    }
    /// # Safety
    /// Physical services remain live for this operation and do not reenter. No
    /// glyph/source loan may survive another pool mutation or owner destruction.
    #[optimize(speed)]
    pub unsafe fn with_cache<R>(
        &mut self,
        services: &pool::Services,
        operation: impl for<'cache> FnOnce(&mut pool::Cache<'cache>) -> R,
    ) -> R {
        let face = self.face.as_ptr();
        let parsed = ptr::addr_of_mut!((*face).parsed).cast::<ParsedFont<'_>>();
        let mut cache = pool::Cache {
            styles: (*parsed).styles,
            slots: &(*parsed).slots,
            advances: ptr::addr_of_mut!((*face).advances).cast(),
            advance_sizes: ptr::addr_of_mut!((*face).advance_sizes).cast(),
            advance_capacities: ptr::addr_of_mut!((*face).advance_capacities).cast(),
            overflow: ptr::addr_of_mut!((*face).overflow).cast(),
            overflow_count: &(*face).overflow_count,
            overflow_next: &(*face).overflow_next,
            stats: ptr::addr_of_mut!((*face).stats),
            file_size: (*face).file_size,
            loaded: (*face).loaded,
            services,
        };
        let result = operation(&mut cache);
        // Pool references are scoped to the operation. Publish addresses from
        // the allocation pointer, not a temporary Resident reference's retag.
        for style in 0..4 {
            let slot = cache.slots[style];
            if slot == 0 {
                continue;
            }
            let resident = cache.styles.add(usize::from(slot - 1));
            let stub = ptr::addr_of!((*resident).stub);
            let mini = ptr::addr_of!((*resident).mini);
            let data = (*resident).font;
            if data.addr() == stub.addr() {
                ptr::addr_of_mut!((*resident).font).write(stub);
            } else if data.addr() == mini.addr() {
                ptr::addr_of_mut!((*resident).font).write(mini);
            }
        }
        result
    }
}
unsafe extern "C" fn coverage(context: *mut c_void, cp: u32) -> bool {
    let (mut face, style) = FaceOwner::from_context(context);
    face.with_cache(&unused_services(), |cache| cache.coverage(style, cp))
}
fn unused_services() -> pool::Services {
    pool::Services {
        context: ptr::null_mut(),
        open,
        close,
        read,
        alloc,
        free: unused_free,
        heap,
        clock,
        corrupt,
        diagnostic: None,
    }
}
extern "C" fn unused_free(_: *mut u8, _: bool) {}
impl Drop for FaceOwner<'_> {
    fn drop(&mut self) {
        unsafe {
            let free_owner = self.face.as_ref().free_owner.assume_init();
            if self.face.as_ref().loaded {
                self.end_first_page_records();
                let free_resident = self
                    .face
                    .as_ref()
                    .parsed
                    .assume_init_ref()
                    .allocator
                    .free_resident;
                let services = pool::Services {
                    context: ptr::null_mut(),
                    open,
                    close,
                    read,
                    alloc,
                    free: free_resident,
                    heap,
                    clock,
                    corrupt,
                    diagnostic: None,
                };
                self.with_cache(&services, |pool| {
                    pool.clear_overflow();
                    pool.clear_advances();
                });
                self.face.as_mut().parsed.assume_init_drop();
            }
            free_owner(self.face.as_ptr().cast(), OWNER_BYTES);
        }
    }
}
extern "C" fn open(_: *mut c_void) -> bool {
    false
}
extern "C" fn close(_: *mut c_void, _: bool) {}
extern "C" fn read(_: *mut c_void, _: u32, _: *mut u8, _: usize, _: bool) -> bool {
    false
}
extern "C" fn alloc(_: usize, _: bool) -> *mut u8 {
    ptr::null_mut()
}
extern "C" fn heap(_: bool) -> u32 {
    0
}
extern "C" fn clock() -> u32 {
    0
}
extern "C" fn corrupt(_: *mut c_void, _: *const crate::font::raw::Glyph, _: u32) {}

const _: () = assert!(mem::size_of::<FaceOwner<'_>>() == mem::size_of::<usize>());
