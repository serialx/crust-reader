//! SD faces and resident caches belong to the explicit loaded-font owner.
use crate::font_registry::Owner;
use core::{
    ffi::{c_char, c_void, CStr},
    pin::{pin, Pin},
    ptr,
    sync::atomic::{AtomicBool, Ordering},
};
use xp_core::{
    font::{
        raw::{FontData, Glyph},
        runtime::{ClearKind, Prewarm},
    },
    sdfont::{
        self,
        control::Control,
        io::{self, Slot},
        owner::FaceOwner,
        parser::Allocator,
        pool,
    },
};

#[cfg(any(test, feature = "sd-font-catalog"))]
#[path = "font_catalog.rs"]
pub(crate) mod catalog;

#[cfg(any(test, feature = "app-test"))]
use xp_core::font::manager::Family;
#[cfg(any(test, feature = "app-test", feature = "sd-font-catalog"))]
use xp_core::font::manager::Mode;

unsafe extern "C" {
    #[cfg(not(target_has_atomic = "8"))]
    fn __atomic_exchange_1(value: *mut u8, desired: u8, order: i32) -> u8;
    fn xp_native_chapter_font_owner(context: *mut c_void) -> *const Owner;
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    pub(crate) fn xp_native_sd_source_identity(path: *const c_char, identity: *mut u32) -> bool;
    pub(crate) fn xp_native_sd_handle_init(slot: *mut Slot);
    pub(crate) fn xp_native_sd_handle_destroy(slot: *mut Slot);
    pub(crate) fn xp_native_sd_file_open(
        slot: *mut Slot,
        path: *const c_char,
        size: *mut u32,
    ) -> u8;
    pub(crate) fn xp_native_sd_file_read(slot: *mut Slot, bytes: *mut u8, length: usize) -> i32;
    pub(crate) fn xp_native_sd_file_seek(slot: *mut Slot, offset: u32) -> u8;
    pub(crate) fn xp_native_sd_file_close(slot: *mut Slot);
    #[cfg(any(test, feature = "sd-font-catalog"))]
    pub(crate) fn xp_native_sd_allocate(bytes: usize, domain: u8) -> *mut u8;
    #[cfg(not(any(test, feature = "sd-font-catalog")))]
    pub(crate) fn xp_native_sd_allocate(bytes: usize, resident: bool) -> *mut u8;
    pub(crate) fn xp_native_sd_free(bytes: *mut u8, resident: bool);
    pub(crate) fn xp_native_sd_diagnostic(
        path: *const c_char,
        event: u32,
        args: *const u32,
        style: u32,
        index: u32,
        seek_failed: bool,
        #[cfg(any(test, feature = "sd-font-catalog"))] other: *const c_char,
    );
    // SAFETY: The heap query reports a size for any capability mask.
    #[cfg(not(crust_shipping))]
    pub(crate) safe fn heap_caps_get_largest_free_block(caps: u32) -> usize;
    // SAFETY: The heap query sums free bytes for any capability mask.
    #[cfg(not(crust_shipping))]
    pub(crate) safe fn heap_caps_get_free_size(caps: u32) -> usize;
    #[cfg(not(crust_shipping))]
    fn esp_timer_get_time() -> i64;
}
#[cfg(crust_shipping)]
pub(crate) use crust_platform::{
    free_bytes as heap_caps_get_free_size, largest_block as heap_caps_get_largest_free_block,
};
static CORRUPT_NOTICE: AtomicBool = AtomicBool::new(false);
pub(crate) static MEMORY: Allocator = Allocator {
    styles: allocate_internal,
    resident: allocate_resident,
    free_styles: free_internal,
    free_resident: xp_native_sd_free,
};
unsafe extern "C" fn allocate_internal(bytes: usize) -> *mut u8 {
    #[cfg(any(test, feature = "sd-font-catalog"))]
    {
        xp_native_sd_allocate(bytes, 0)
    }
    #[cfg(not(any(test, feature = "sd-font-catalog")))]
    {
        xp_native_sd_allocate(bytes, false)
    }
}
unsafe extern "C" fn allocate_resident(bytes: usize) -> *mut u8 {
    #[cfg(any(test, feature = "sd-font-catalog"))]
    {
        xp_native_sd_allocate(bytes, 1)
    }
    #[cfg(not(any(test, feature = "sd-font-catalog")))]
    {
        xp_native_sd_allocate(bytes, true)
    }
}
#[cfg(any(test, feature = "sd-font-catalog"))]
unsafe extern "C" fn allocate(bytes: usize, resident: bool) -> *mut u8 {
    xp_native_sd_allocate(bytes, u8::from(resident))
}
unsafe extern "C" fn free_internal(bytes: *mut u8, _: usize) {
    xp_native_sd_free(bytes, false)
}
unsafe extern "C" fn heap(largest: bool) -> u32 {
    // ESP.get{Free,MaxAlloc}Heap use MALLOC_CAP_INTERNAL (also on PSRAM boards).
    if largest {
        heap_caps_get_largest_free_block(1 << 11) as u32
    } else {
        heap_caps_get_free_size(1 << 11) as u32
    }
}
unsafe extern "C" fn clock() -> u32 {
    #[cfg(crust_shipping)]
    return (crust_platform::micros() / 1000) as u32;
    #[cfg(not(crust_shipping))]
    {
        (esp_timer_get_time() as u64 / 1000) as u32
    }
}
struct Physical;
// SAFETY: native leaves construct and operate only the pinned, correctly sized slot.
unsafe impl io::Physical for Physical {
    unsafe fn init(&mut self, slot: *mut Slot) {
        xp_native_sd_handle_init(slot);
    }
    unsafe fn destroy(&mut self, slot: *mut Slot) {
        xp_native_sd_handle_destroy(slot);
    }
    unsafe fn open(&mut self, slot: *mut Slot, path: &CStr) -> Option<u32> {
        let mut size = 0;
        (xp_native_sd_file_open(slot, path.as_ptr(), &mut size) != 0).then_some(size)
    }
    unsafe fn read(&mut self, slot: *mut Slot, bytes: &mut [u8]) -> usize {
        xp_native_sd_file_read(slot, bytes.as_mut_ptr(), bytes.len()).max(0) as usize
    }
    unsafe fn seek(&mut self, slot: *mut Slot, offset: u32) -> bool {
        xp_native_sd_file_seek(slot, offset) != 0
    }
    unsafe fn finish(&mut self, slot: *mut Slot) {
        xp_native_sd_file_close(slot);
    }
    fn diagnostic(&mut self, event: u32, a: u32, b: u32, c: u32) {
        unsafe {
            xp_native_sd_diagnostic(
                c"".as_ptr(),
                0x100 + event,
                [a, b, c, 0].as_ptr(),
                0,
                0,
                false,
                #[cfg(any(test, feature = "sd-font-catalog"))]
                ptr::null(),
            );
        }
    }
    fn parse_error(detail: &sdfont::Diagnostic, style: u32, index: u32) {
        unsafe {
            xp_native_sd_diagnostic(
                c"".as_ptr(),
                0x200 + detail.kind as u32,
                detail.args.as_ptr(),
                style,
                index,
                false,
                #[cfg(any(test, feature = "sd-font-catalog"))]
                ptr::null(),
            );
        }
    }
}
struct PoolIo<'a> {
    files: Pin<&'a mut io::Files<Physical>>,
    face: *mut c_void,
    path: *const c_char,
}
unsafe extern "C" fn open(raw: *mut c_void) -> bool {
    let io = &mut *raw.cast::<PoolIo<'_>>();
    io.files.as_mut().open(CStr::from_ptr(io.path)).is_some()
}
unsafe extern "C" fn close(raw: *mut c_void, release: bool) {
    (*raw.cast::<PoolIo<'_>>()).files.as_mut().close(release);
}
unsafe extern "C" fn read(
    raw: *mut c_void,
    offset: u32,
    bytes: *mut u8,
    length: usize,
    seek: bool,
) -> bool {
    let io = &mut *raw.cast::<PoolIo<'_>>();
    (!seek || io.files.as_mut().seek(offset))
        && io
            .files
            .as_mut()
            .read(core::slice::from_raw_parts_mut(bytes, length))
            == length
}
type PoolRead = unsafe extern "C" fn(*mut c_void, u32, *mut u8, usize, bool) -> bool;

unsafe extern "C" fn remember_record(
    raw: *mut c_void,
    offset: u32,
    bytes: *mut u8,
    length: usize,
    seek: bool,
) -> bool {
    let ok = read(raw, offset, bytes, length, seek);
    if ok && length == 16 {
        let io = &mut *raw.cast::<PoolIo<'_>>();
        FaceOwner::from_context(io.face)
            .0
            .records()
            .unwrap()
            .as_mut()
            .remember(offset, bytes.cast::<[u8; 16]>().read());
    }
    ok
}

unsafe extern "C" fn reuse_record(
    raw: *mut c_void,
    offset: u32,
    bytes: *mut u8,
    length: usize,
    seek: bool,
) -> bool {
    let io = &mut *raw.cast::<PoolIo<'_>>();
    let mut table = FaceOwner::from_context(io.face).0.records().unwrap();
    let table = table.as_mut();
    if length == 16 {
        if let Some(record) = table.get(offset) {
            bytes.cast::<[u8; 16]>().write(record);
            table.seek_after_hit = true;
            return true;
        }
    }
    // A hit advanced the logical cursor without moving the file handle.
    let seek = seek || table.seek_after_hit;
    table.seek_after_hit = false;
    read(raw, offset, bytes, length, seek)
}

pub(crate) unsafe fn begin_first_page_records(owner: *const Owner, font: i32) {
    if !owner.is_null() {
        if let Some(face) = control(owner).face(font) {
            face.begin_first_page_records();
        }
    }
}

#[inline(never)]
pub(crate) unsafe fn end_first_page_records(owner: *const Owner) {
    if !owner.is_null() {
        control(owner).end_first_page_records();
    }
}

unsafe extern "C" fn corrupt(raw: *mut c_void, glyph: *const Glyph, cp: u32) {
    let io = &*raw.cast::<PoolIo<'_>>();
    let (mut face, _) = FaceOwner::from_context(io.face);
    let (first, log) = face.report_corrupt();
    if first {
        CORRUPT_NOTICE.store(true, Ordering::SeqCst);
    }
    if log {
        let g = &*glyph;
        xp_native_sd_diagnostic(
            io.path,
            0x300,
            [
                cp,
                u32::from(g.width) << 16 | u32::from(g.height),
                u32::from(g.data_length),
                g.data_offset,
            ]
            .as_ptr(),
            0,
            0,
            false,
            #[cfg(any(test, feature = "sd-font-catalog"))]
            ptr::null(),
        );
    }
}
unsafe extern "C" fn diagnostic(raw: *mut c_void, event: u32, a: u32, b: u32, c: u32, d: u32) {
    let io = &*raw.cast::<PoolIo<'_>>();
    xp_native_sd_diagnostic(
        io.path,
        event,
        [a, b, c, d].as_ptr(),
        0,
        0,
        io.files.seek_failed(),
        #[cfg(any(test, feature = "sd-font-catalog"))]
        ptr::null(),
    );
}
unsafe fn with_pool<R>(
    face: &mut FaceOwner<'_>,
    invalidate: bool,
    operation: impl FnOnce(&mut pool::Cache) -> R,
) -> R {
    with_pool_read(face, invalidate, read, operation)
}

#[optimize(speed)]
unsafe fn with_pool_read<R>(
    face: &mut FaceOwner<'_>,
    invalidate: bool,
    record_read: PoolRead,
    operation: impl FnOnce(&mut pool::Cache) -> R,
) -> R {
    if invalidate {
        face.invalidate();
    }
    let mut files = pin!(io::Files::new(Physical));
    let mut io = PoolIo {
        files: files.as_mut(),
        face: face.address().cast_mut(),
        path: face.path().as_ptr(),
    };
    let services = pool::Services {
        context: (&mut io as *mut PoolIo<'_>).cast(),
        open,
        close,
        read: if face.records().is_some() {
            record_read
        } else {
            read
        },
        #[cfg(any(test, feature = "sd-font-catalog"))]
        alloc: allocate,
        #[cfg(not(any(test, feature = "sd-font-catalog")))]
        alloc: xp_native_sd_allocate,
        free: xp_native_sd_free,
        heap,
        clock,
        corrupt,
        diagnostic: Some(diagnostic),
    };
    face.with_cache(&services, operation)
}
#[cfg(feature = "display-uc8253")]
pub(crate) mod metrics {
    extern crate alloc;
    use super::*;
    use alloc::boxed::Box;
    use xp_core::sdfont::owner::FirstPageRecords;
    enum State {
        Cold,
        Open,
        Closed,
        Failed,
    }
    // The table is lent to prewarm as well. The handle never leaves preparation.
    #[repr(C)]
    struct Workspace {
        records: FirstPageRecords,
        files: io::Files<Physical>,
        state: State,
    }

    #[cfg(target_pointer_width = "32")]
    const _: () = assert!(core::mem::size_of::<Workspace>() <= 3240);
    unsafe fn begin(face: &mut FaceOwner<'_>) {
        let Some(space) = crate::app::stable_owner::allocate(|p: *mut Workspace| {
            FirstPageRecords::initialize(ptr::addr_of_mut!((*p).records), true);
            ptr::addr_of_mut!((*p).files).write(io::Files::new(Physical));
            ptr::addr_of_mut!((*p).state).write(State::Cold);
        }) else {
            return;
        };
        face.lend_file_records(core::ptr::NonNull::new_unchecked(
            Box::into_raw(space).cast(),
        ));
    }
    pub unsafe fn failed(face: &FaceOwner<'_>) -> bool {
        face.file_records().is_some_and(|table| {
            matches!((*table.cast::<Workspace>().as_ptr()).state, State::Failed)
        })
    }
    pub unsafe fn close(face: &mut FaceOwner<'_>) {
        if let Some(table) = face.file_records() {
            let w = &mut *table.cast::<Workspace>().as_ptr();
            if matches!(w.state, State::Open) {
                Pin::new_unchecked(&mut w.files).close(true);
            }
            if !matches!(w.state, State::Failed) {
                w.state = State::Closed;
            }
        }
    }
    pub unsafe fn end(face: &mut FaceOwner<'_>) {
        if let Some(table) = face.take_file_records() {
            drop(Box::from_raw(table.cast::<Workspace>().as_ptr()));
        }
    }
    // The list still borrows the resident tables. Copy a clock glyph from
    // its validated file record without paging or evicting those tables.
    pub unsafe fn clock_pixels(
        face: &mut FaceOwner<'_>,
        style: usize,
        cp: u32,
        pixels: &mut [u8],
    ) -> Option<()> {
        let g = glyph(face, style, cp)?.read();
        if pixels.len() != usize::from(g.data_length) {
            return None;
        }
        let offset = face.parsed().style(style as u8)?.offsets[6].checked_add(g.data_offset)?;
        let w = &mut *face.file_records()?.cast::<Workspace>().as_ptr();
        let mut file = Pin::new_unchecked(&mut w.files);
        (matches!(w.state, State::Open)
            && file.as_mut().seek(offset)
            && file.as_mut().read(pixels) == pixels.len())
        .then_some(())
    }

    #[optimize(speed)]
    pub unsafe fn glyph(face: &mut FaceOwner<'_>, style: usize, cp: u32) -> Option<*const Glyph> {
        let offset = face.metric_offset(style, cp)?;
        if face.take_metric_request() {
            begin(face);
        }
        let w = &mut *face.file_records()?.cast::<Workspace>().as_ptr();
        if let Some(g) = w.records.metric(offset) {
            return Some(g);
        }
        let mut file = Pin::new_unchecked(&mut w.files);
        match w.state {
            State::Failed | State::Closed => return None,
            State::Cold => {
                w.state = State::Failed;
                file.as_mut().open(face.path())?;
                w.state = State::Open;
            }
            State::Open => {}
        }
        let mut bytes = [0; 16];
        if !file.as_mut().seek(offset)
            || file.as_mut().read(&mut bytes) != bytes.len()
            || !face.valid_metric(style, &bytes)
        {
            w.state = State::Failed;
            file.close(true);
            return None;
        }
        let glyph = w.records.insert_metric(offset, bytes);
        if cp == 32 {
            face.admit_space(style, glyph.read());
        }
        Some(glyph)
    }
}
// Each answer runs in its own frame. A replay can open the metrics file, and the pool
// can open the face. Neither open lies under the locals of the other.
#[optimize(speed)]
unsafe extern "C" fn miss(context: *mut c_void, cp: u32) -> *const Glyph {
    #[cfg(any(feature = "display-uc8253", feature = "app-test"))]
    if FaceOwner::from_context(context).0.screen_replay() {
        return replay_miss(context, cp);
    }
    pool_miss(context, cp)
}
#[cfg(any(feature = "display-uc8253", feature = "app-test"))]
#[inline(never)]
#[optimize(speed)]
unsafe extern "C" fn replay_miss(context: *mut c_void, cp: u32) -> *const Glyph {
    let (mut face, style) = FaceOwner::from_context(context);
    if let Some(glyph) = face.resident_overflow(style, cp) {
        return glyph;
    }
    #[cfg(feature = "display-uc8253")]
    if let Some(g) = metrics::glyph(&mut face, style, cp) {
        return g;
    }
    face.note_screen_miss(style, cp);
    ptr::null()
}
#[inline(never)]
#[optimize(speed)]
unsafe extern "C" fn pool_miss(context: *mut c_void, cp: u32) -> *const Glyph {
    let (mut face, style) = FaceOwner::from_context(context);
    with_pool(&mut face, true, |cache| cache.miss(style, cp))
}
pub(crate) unsafe fn control<'a>(owner: *const Owner) -> &'a mut Control<'static> {
    &mut *(*owner).sd.get()
}
/// # Safety
/// Owner is serialized; no loan of a removed face survives. None removes every
/// reader face. Shapers keep the path of a font file, so they go first.
pub(crate) unsafe fn unload(owner: *const Owner, id: Option<i32>) {
    crate::font_registry::release_shaping();
    control(owner).unload(ptr::addr_of_mut!((*owner.cast_mut()).registry), id);
}
/// # Safety
/// Context lends an initialized owner; request and fallback are synchronous and
/// serialized. Fallback handles builtin/vector fonts only and cannot reenter SD.
#[cfg(not(crust_shipping))]
#[cfg(any(test, feature = "sd-font-catalog"))]
#[no_mangle]
pub unsafe extern "C" fn xp_sd_font_chapter(
    context: *mut c_void,
    request: *const xp_layout::chapter::assembly::runtime::FontOperation,
    fallback: xp_layout::chapter::assembly::runtime::FontFallback,
) -> i32 {
    use xp_layout::chapter::assembly::runtime::FontOperationKind;
    let request = &*request;
    let Some(kind) = request.kind() else { return 0 };
    let owner = xp_native_chapter_font_owner(context);
    let result = match kind {
        FontOperationKind::Variant => {
            catalog::variant(owner, request.font, f32::from_bits(request.argument))
        }
        FontOperationKind::Ready => catalog::ready(owner, request.font, request.argument as i32),
    };
    result.unwrap_or_else(|| fallback(context, request))
}
#[cfg(any(test, feature = "sd-font-catalog"))]
unsafe fn load_face(owner: *const Owner, face: FaceOwner<'static>) -> Option<FaceOwner<'static>> {
    let mut files = pin!(io::Files::new(Physical));
    let mut face = face.read(files.as_mut(), MEMORY, &(*owner).intervals)?;
    face.bind((*owner).registry.generation, miss);
    Some(face)
}
pub(crate) unsafe fn resolve(owner: *const Owner, id: i32, style: u8) -> Option<u8> {
    control(owner)
        .face(id)
        .map(|face| with_pool(face, false, |cache| cache.resolve(usize::from(style)) as u8))
}
pub(crate) unsafe fn prewarm(owner: *const Owner, id: i32, request: Prewarm<'_>) -> Option<i32> {
    control(owner).face(id).map(|face| {
        #[cfg(feature = "display-uc8253")]
        if metrics::failed(face) {
            return -1;
        }
        let missed = with_pool_read(face, true, reuse_record, |cache| {
            cache.prewarm_span(
                request.text.to_bytes(),
                request.styles,
                request.metadata_only,
                request.load_kern_lig,
                request.accumulate,
            )
        });
        face.end_first_page_records();
        missed
    })
}
pub(crate) unsafe fn resident(
    owner: *const Owner,
    id: i32,
    style: u8,
    text: *const u8,
    len: usize,
    metadata: bool,
) {
    #[cfg(any(feature = "display-uc8253", feature = "app-test"))]
    if crate::font_runtime::screen::observe(
        owner,
        id,
        style,
        core::slice::from_raw_parts(text, len),
    ) {
        return;
    }
    #[cfg(feature = "app-test")]
    if control(owner).face(id).is_none() {
        crate::font_registry::xp_native_sd_font_resident_slice(
            (*owner).native,
            id,
            style,
            text,
            len,
            u8::from(metadata),
        );
        return;
    }
    if let Some(face) = control(owner).face(id) {
        with_pool_read(face, true, reuse_record, |cache| {
            cache.prewarm_span(
                core::slice::from_raw_parts(text, len),
                1 << (style & 3),
                metadata,
                false,
                true,
            )
        });
    }
}
pub(crate) unsafe fn clear(owner: *const Owner, id: i32, kind: ClearKind) -> bool {
    let Some(face) = control(owner).face(id) else {
        return false;
    };
    with_pool(face, true, |cache| {
        if kind == ClearKind::Frame {
            cache.clear_cache();
            return;
        }
        cache.clear_face();
    });
    true
}
pub(crate) unsafe fn reset(owner: *const Owner, id: i32) -> bool {
    let Some(face) = control(owner).face(id) else {
        return false;
    };
    with_pool(face, false, |cache| {
        cache.stats.write(pool::Stats::default())
    });
    true
}
/// # Safety
/// Owner is initialized and serialized. Family strings/files are borrowed only
/// until return; no glyph/source/registry loan survives this mutation.
#[cfg(any(test, feature = "app-test"))]
#[no_mangle]
pub unsafe extern "C" fn xp_sd_font_load(
    owner: *mut Owner,
    family: *const Family,
    points: u8,
    id: i32,
    mode: u8,
) -> i32 {
    let mode = match mode {
        0 => Mode::Replace,
        1 => Mode::ExtraSize,
        2 => Mode::Variant,
        _ => return 0,
    };
    let generation = (*owner).registry.generation;
    control(owner)
        .load_borrowed(
            &*family,
            points,
            id,
            mode,
            ptr::addr_of_mut!((*owner).registry),
            crate::font_registry::release_shaping,
            |face| {
                let mut files = pin!(io::Files::new(Physical));
                let mut face = face.read(files.as_mut(), MEMORY, &(*owner).intervals)?;
                face.bind(generation, miss);
                Some(face)
            },
        )
        .unwrap_or(0)
}
/// # Safety
/// Owner is serialized; no loan survives unregister-before-free.
#[cfg(any(test, feature = "app-test"))]
#[no_mangle]
pub unsafe extern "C" fn xp_sd_font_unload(owner: *mut Owner, id: i32, all: u8) {
    unload(owner, if all != 0 { None } else { Some(id) });
}
/// # Safety
/// Name is borrowed until replacement, full unload or drop; size is writable.
#[cfg(any(test, feature = "app-test"))]
#[no_mangle]
pub unsafe extern "C" fn xp_sd_font_current(owner: *const Owner, size: *mut u8) -> *const c_char {
    *size = (*(*owner).sd.get()).points();
    Control::family_pointer((*owner).sd.get())
}
/// # Safety
/// Family is readable and terminated; owner is initialized and serialized.
#[cfg(any(test, feature = "app-test"))]
#[no_mangle]
pub unsafe extern "C" fn xp_sd_font_id(
    owner: *const Owner,
    family: *const c_char,
    length: usize,
    size: u8,
) -> i32 {
    control(owner).get_bytes(
        if length == 0 {
            &[]
        } else {
            core::slice::from_raw_parts(family.cast(), length)
        },
        size,
    )
}
/// # Safety
/// Getter lends terminated strings until the next getter call. No descriptor or
/// glyph loan survives this synchronous, serialized prewarm operation.
#[no_mangle]
pub unsafe extern "C" fn xp_sd_font_prewarm(
    owner: *const Owner,
    id: i32,
    getter: unsafe extern "C" fn(*const c_void, u32) -> *const u8,
    context: *const c_void,
    count: u32,
    styles: u8,
    metadata: u8,
    kern: u8,
    accumulate: u8,
) -> i32 {
    #[cfg(any(feature = "display-uc8253", feature = "app-test"))]
    {
        let cache = &*(*owner).cache.get();
        if cache.collecting_screen() || cache.checking_pixels() {
            for index in 0..count {
                let text = getter(context, index);
                if !text.is_null() {
                    let bytes = core::ffi::CStr::from_ptr(text.cast()).to_bytes();
                    for style in 0..4 {
                        if styles & (1 << style) != 0 {
                            crate::font_runtime::screen::observe(owner, id, style, bytes);
                        }
                    }
                }
            }
        }
        if cache.screen_resident() {
            return 0;
        }
    }
    let Some(face) = control(owner).face(id) else {
        return 0;
    };
    let missed = with_pool_read(face, true, reuse_record, |cache| {
        cache.prewarm(
            getter,
            context,
            count,
            styles,
            metadata != 0,
            kern != 0,
            accumulate != 0,
        )
    });
    face.end_first_page_records();
    missed
}
/// # Safety
/// Process notice is shared only by the serialized font owner and reader.
#[no_mangle]
pub unsafe extern "C" fn xp_sd_font_take_corrupt_notice() -> u8 {
    #[cfg(target_has_atomic = "8")]
    {
        u8::from(CORRUPT_NOTICE.swap(false, Ordering::SeqCst))
    }
    #[cfg(not(target_has_atomic = "8"))]
    {
        // C3 uses std::atomic<bool>'s compiler runtime; 5 is __ATOMIC_SEQ_CST.
        __atomic_exchange_1(CORRUPT_NOTICE.as_ptr().cast(), 0, 5)
    }
}

pub(crate) unsafe fn bitmap(font: *const FontData, glyph: *const Glyph) -> *const u8 {
    FaceOwner::from_context((*font).glyph_miss_ctx)
        .0
        .bitmap(font, glyph)
}

// Both FFI entry points borrow their descriptors and bytes until prepare returns.
#[derive(Clone)]
enum Segments<'a> {
    Spans(core::slice::Iter<'a, xp_layout::para::paragraph::Span>),
    Texts(&'a pool::Texts, core::ops::Range<usize>),
}

impl<'a> Iterator for Segments<'a> {
    type Item = &'a [u8];

    fn next(&mut self) -> Option<Self::Item> {
        // Each index comes from the length supplied with the borrowed arrays.
        unsafe {
            match self {
                Self::Spans(spans) => spans.next().map(|span| bytes(span.data, span.len as usize)),
                Self::Texts(texts, indices) => indices
                    .next()
                    .map(|i| bytes(*texts.segments.add(i), *texts.lengths.add(i))),
            }
        }
    }
}

#[optimize(speed)]
unsafe fn prepare<'a>(
    owner: *const Owner,
    id: i32,
    segments: Segments<'a>,
    space: bool,
    hyphen: bool,
    styles: u8,
    small: bool,
) -> i32 {
    let Some(face) = control(owner).face(id) else {
        return 0;
    };
    // The retained BiDi workspace is shared with measurement; no shaped string is copied.
    let rtl = segments
        .clone()
        .any(|s| s.iter().any(|b| (0xd6..=0xdb).contains(b)));
    let visit = |emit: &mut dyn FnMut(&[u8])| {
        let work = if rtl {
            crate::font_registry::acquire_bidi()
        } else {
            ptr::null_mut()
        };
        for segment in segments.clone() {
            emit(segment);
            if work.is_null() {
                continue;
            }
            // Packed paragraph words are separated by NUL, just like native segments.
            for word in segment.split(|&b| b == 0) {
                for token in word.split(|b| matches!(b, b' ' | b'\n' | b'\r' | b'\t')) {
                    if !token.iter().any(|b| (0xd6..=0xdb).contains(b)) {
                        continue;
                    }
                    match xp_core::bidi::visual_diagnostic(token, -1, &mut *work) {
                        Ok(text) => emit(text),
                        Err(xp_core::bidi::VisualError::TooLong) => {
                            crate::font_registry::report(owner, 2, xp_core::bidi::MAX_LINE as u32)
                        }
                        _ => {}
                    }
                }
            }
        }
        if !work.is_null() {
            crate::font_registry::xp_native_bidi_release();
        }
    };
    let mut limit = 0usize;
    visit(&mut |bytes| limit = limit.saturating_add(bytes.len()));
    if small {
        limit = limit.saturating_mul(2);
    }
    with_pool_read(face, true, remember_record, |cache| {
        cache.build_advances_from(limit, styles, |emit| {
            visit(&mut |bytes| {
                let mut at = 0;
                while at < bytes.len() {
                    if bytes[at] == 0 {
                        at += 1;
                        continue;
                    }
                    let Some(cp) = xp_core::utf8::next(bytes, &mut at) else {
                        break;
                    };
                    emit(cp, false);
                    if small {
                        let upper = xp_core::text::small_caps_upper(cp);
                        if upper != cp {
                            emit(upper, false);
                        }
                    }
                }
            });
            if space {
                emit(32, true);
            }
            if hyphen {
                emit(45, true);
            }
        })
    })
}
unsafe fn bytes<'a>(data: *const u8, length: usize) -> &'a [u8] {
    if length == 0 {
        &[]
    } else {
        core::slice::from_raw_parts(data, length)
    }
}
/// # Safety
/// Spans and their NUL-separated word bytes are borrowed for this serialized call.
#[no_mangle]
#[optimize(speed)]
pub unsafe extern "C" fn xp_sd_font_prepare_spans(
    context: *mut c_void,
    id: i32,
    spans: *const xp_layout::para::paragraph::Span,
    count: u32,
    space: u8,
    hyphen: u8,
    styles: u8,
    small: u8,
) {
    let spans = if count == 0 {
        &[]
    } else {
        core::slice::from_raw_parts(spans, count as usize)
    };
    prepare(
        context.cast(),
        id,
        Segments::Spans(spans.iter()),
        space != 0,
        hyphen != 0,
        styles,
        small != 0,
    );
}
/// # Safety
/// Context is a live native chapter sink. Its borrowed owner and spans remain
/// serialized and valid for this call; the address leaf performs no policy.
#[no_mangle]
pub unsafe extern "C" fn xp_sd_font_prepare_chapter(
    context: *mut c_void,
    id: i32,
    spans: *const xp_layout::para::paragraph::Span,
    count: u32,
    space: u8,
    hyphen: u8,
    styles: u8,
    small: u8,
) {
    xp_sd_font_prepare_spans(
        xp_native_chapter_font_owner(context).cast_mut().cast(),
        id,
        spans,
        count,
        space,
        hyphen,
        styles,
        small,
    );
}
/// # Safety
/// Descriptor arrays and their bytes are borrowed until return; extra is null.
#[no_mangle]
#[optimize(speed)]
pub unsafe extern "C" fn xp_sd_font_prepare(
    owner: *const Owner,
    id: i32,
    texts: *const pool::Texts,
    styles: u8,
) -> i32 {
    let texts = &*texts;
    prepare(
        owner,
        id,
        Segments::Texts(texts, 0..texts.count),
        texts.space,
        texts.hyphen,
        styles,
        texts.small_caps,
    )
}

#[cfg(feature = "app-test")]
pub(crate) unsafe fn is_native_test_face(_: *const Owner, font: *const FontData) -> bool {
    !(*font).glyph_miss_handler.is_some_and(|handler| {
        core::ptr::fn_addr_eq(
            handler,
            miss as unsafe extern "C" fn(*mut c_void, u32) -> *const Glyph,
        )
    })
}

#[cfg(feature = "vector-fonts")]
#[no_mangle]
unsafe fn xp_sd_batch_buffer(bytes: usize) -> *mut u8 {
    xp_native_sd_allocate(bytes, 3)
}
#[cfg(feature = "vector-fonts")]
#[no_mangle]
unsafe fn xp_sd_batch_free(data: *mut u8) {
    if !data.is_null() {
        xp_native_sd_free(data, true);
    }
}
