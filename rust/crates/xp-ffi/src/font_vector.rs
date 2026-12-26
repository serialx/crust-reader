//! Vector sources and registered families share the loaded-font owner.
#[path = "font_vector/physical.rs"]
mod physical;
#[path = "font_vector/publisher.rs"]
pub(crate) mod publisher;
use crate::font_sd::catalog::CATALOG_MEMORY as METADATA;
use crate::{font_registry::Owner, font_sd::*};
use core::{
    cell::UnsafeCell,
    ffi::{c_void, CStr},
    mem::{self, MaybeUninit},
    ptr::{self, NonNull},
    slice,
};
use physical::Native;
use xp_core::{
    font::{
        runtime::{ClearKind, Prewarm},
        vector_owned::{registration::Registered, Memory, Pressure, Source},
    },
    sdfont::{
        catalog::Family,
        catalog_storage::{Array, Name},
        io::Slot,
    },
};
unsafe extern "C" {
    fn fiFontMalloc(bytes: usize) -> *mut c_void;
    fn fiFontFree(bytes: *mut c_void);
    // SAFETY: C abort terminates the process without reading caller state.
    safe fn abort() -> !;
}
#[derive(Clone, Copy)]
struct Heap;
unsafe impl Memory for Heap {
    fn allocate(self, bytes: usize, _: usize) -> NonNull<u8> {
        NonNull::new(unsafe { fiFontMalloc(bytes) }.cast()).unwrap_or_else(|| unsafe { abort() })
    }
    unsafe fn deallocate(self, bytes: NonNull<u8>, _: usize, _: usize) {
        fiFontFree(bytes.as_ptr().cast());
    }
    fn largest_psram(self) -> usize {
        heap_caps_get_largest_free_block(1 << 10)
    }
    fn largest_internal(self) -> usize {
        heap_caps_get_largest_free_block((1 << 11) | (1 << 2))
    }
    fn free_internal(self) -> usize {
        heap_caps_get_free_size((1 << 11) | (1 << 2))
    }
}
type Font = Registered<'static, Native, Heap, Evict>;
struct Evict {
    cleared: bool,
    owner: *const Owner,
    active: *const c_void,
}
impl Pressure for Evict {
    fn clear_active_frame(&mut self) -> bool {
        mem::take(&mut self.cleared)
    }
    fn free_default(&mut self) -> usize {
        heap_caps_get_free_size(1 << 12)
    }
    fn render(&mut self) -> usize {
        unsafe {
            // Initial prewarm happens before registration; that owner is not a render sink target.
            self.cleared = crate::font_runtime::scanning(self.owner) == 0
                && handles(state(self.owner)).any(|handle| {
                    handle.face.cast_const() == self.active
                        && (*self.owner).registry.contains(handle.id)
                });
            (*state(self.owner)).active = self.active;
            let freed = crate::font_runtime::release(self.owner, 2);
            (*state(self.owner)).active = ptr::null();
            freed
        }
    }
    fn sd(&mut self) -> usize {
        unsafe { crate::font_runtime::release(self.owner, 3) }
    }
    fn vector(&mut self) -> usize {
        unsafe {
            (*state(self.owner)).active = self.active;
            let freed = crate::font_runtime::release(self.owner, 4);
            (*state(self.owner)).active = ptr::null();
            freed
        }
    }
    fn shaping(&mut self) -> usize {
        unsafe { crate::font_runtime::release(self.owner, crate::font_runtime::EVICT_SHAPING) }
    }
}
#[repr(C)]
struct SourceSlot {
    files: [UnsafeCell<MaybeUninit<Slot>>; 2],
    bytes: *mut u8,
    length: usize,
    capacity: usize,
    size: u32,
    streamed: bool,
    present: bool,
    active: bool,
}
unsafe fn reset_file(file: *mut Slot) {
    xp_native_sd_handle_destroy(file);
    xp_native_sd_handle_init(file);
}
impl SourceSlot {
    unsafe fn close(&mut self) {
        if self.present && self.streamed {
            xp_native_sd_file_close(self.files[usize::from(self.active)].get().cast());
        }
        fiFontFree(self.bytes.cast());
        self.bytes = ptr::null_mut();
        self.length = 0;
        self.capacity = 0;
        self.size = 0;
        self.present = false;
        self.streamed = false;
    }
    unsafe fn open(&mut self, path: &CStr) -> bool {
        // Keep the previous streamed Impl until another stream replaces it.
        let file = self.files[usize::from(!self.active)].get().cast();
        self.length = 0;
        let mut size = 0;
        let opened = xp_native_sd_file_open(file, path.as_ptr(), &mut size) != 0;
        if !opened || size == 0 {
            if opened {
                xp_native_sd_file_close(file);
            }
            reset_file(file);
            return false;
        }
        let len = size as usize;
        let resident = len <= 6 * 1024 * 1024
            && (Heap.largest_psram() >= len || Heap.largest_internal() >= len + 96 * 1024);
        if !resident {
            reset_file(self.files[usize::from(self.active)].get().cast());
            self.active = !self.active;
        }
        let prefix = if !resident && xp_native_sd_file_seek(file, 0) != 0 {
            xp_core::font::vector_identity::prefix_bytes(len, |dst| {
                xp_native_sd_file_read(file, dst.as_mut_ptr(), dst.len()) == dst.len() as i32
            })
        } else {
            len.min(1024 * 1024)
        };
        let count = if resident {
            len
        } else if Heap.largest_psram() > prefix + 256 * 1024 {
            prefix
        } else {
            0
        };
        if count != 0 {
            if count > self.capacity {
                let next = Heap.allocate(count, 1).as_ptr();
                fiFontFree(self.bytes.cast());
                self.bytes = next;
                self.capacity = count;
            }
            if (resident || xp_native_sd_file_seek(file, 0) != 0)
                && xp_native_sd_file_read(file, self.bytes, count) == count as i32
            {
                self.length = count;
            }
            if resident {
                xp_native_sd_file_close(file);
                reset_file(file);
                if self.length != count {
                    return false;
                }
            }
        }
        self.streamed = !resident;
        self.present = true;
        self.size = size;
        if self.streamed {
            xp_native_sd_diagnostic(
                path.as_ptr(),
                0x600,
                &[size / 1024, (self.length / 1024) as u32, 0, 0] as *const u32,
                0,
                0,
                false,
                ptr::null(),
            );
        }
        true
    }
    unsafe fn view(&self) -> Source<'static> {
        if !self.present {
            return Source::Missing;
        }
        let bytes = if self.length == 0 {
            &[]
        } else {
            slice::from_raw_parts(self.bytes, self.length)
        };
        if self.streamed {
            Source::Stream {
                file: NonNull::new_unchecked(self.files[usize::from(self.active)].get().cast()),
                size: self.size,
                prefix: bytes,
            }
        } else {
            Source::Resident(bytes)
        }
    }
}
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Handle {
    face: *mut c_void,
    pub(crate) id: i32,
    used: u32,
}
impl Handle {
    const EMPTY: Self = Self {
        face: ptr::null_mut(),
        id: 0,
        used: 0,
    };
}
#[repr(C)]
pub(crate) struct State {
    sources: [SourceSlot; 4],
    reader: Handle,
    custom: *mut CustomUi,
    book: *mut c_void,
    ui: Array<*mut c_void>,
    ui_ids: Array<i32>,
    variants: Array<Handle>,
    name: Name,
    points: u8,
    clock: u32,
    active: *const c_void,
}
unsafe fn state(owner: *const Owner) -> *mut State {
    (*owner).vector.get()
}
pub(crate) unsafe fn initialize(owner: *mut Owner) {
    let s = state(owner);
    ptr::addr_of_mut!((*s).reader).write(Handle::EMPTY);
    ptr::addr_of_mut!((*s).custom).write(ptr::null_mut());
    ptr::addr_of_mut!((*s).book).write(ptr::null_mut());
    ptr::addr_of_mut!((*s).ui).write(Array::new());
    ptr::addr_of_mut!((*s).ui_ids).write(Array::new());
    ptr::addr_of_mut!((*s).variants).write(Array::new());
    ptr::addr_of_mut!((*s).name).write(Name::new());
    ptr::addr_of_mut!((*s).points).write(0);
    ptr::addr_of_mut!((*s).clock).write(0);
    ptr::addr_of_mut!((*s).active).write(ptr::null());
    initialize_sources(ptr::addr_of_mut!((*s).sources));
}

unsafe fn initialize_sources(sources: *mut [SourceSlot; 4]) {
    for i in 0..4 {
        let source = sources.cast::<SourceSlot>().add(i);
        source.write(SourceSlot {
            files: core::array::from_fn(|_| UnsafeCell::new(MaybeUninit::uninit())),
            active: false,
            bytes: ptr::null_mut(),
            length: 0,
            capacity: 0,
            size: 0,
            streamed: false,
            present: false,
        });
        for file in &(*source).files {
            xp_native_sd_handle_init(file.get().cast());
        }
    }
}
unsafe fn handles<'a>(s: *const State) -> impl Iterator<Item = Handle> + 'a {
    core::iter::once((*s).reader)
        .chain(
            (*s).ui
                .values()
                .iter()
                .zip((*s).ui_ids.values())
                .map(|(&face, &id)| Handle { face, id, used: 0 }),
        )
        .chain((*s).variants.values().iter().copied())
        .chain(publisher::handles(s))
        .chain(
            (*s).custom
                .as_ref()
                .into_iter()
                .flat_map(|ui| ui.handles.iter().copied()),
        )
}
unsafe fn free(face: *mut c_void) {
    if !face.is_null() {
        ptr::drop_in_place(face.cast::<Font>());
        xp_native_sd_free(face.cast(), false);
    }
}
unsafe fn clear_variants(owner: *const Owner) {
    let s = state(owner);
    for h in (*s).variants.values() {
        (*owner.cast_mut()).registry.remove(h.id);
    }
    for h in (*s).variants.values() {
        free(h.face);
    }
    (*s).variants.clear();
}
pub(crate) unsafe fn prepare(owner: *const Owner) {
    assert!((*state(owner)).variants.reserve_exact(5, &METADATA));
}
pub(crate) unsafe fn unload(owner: *const Owner) {
    let s = state(owner);
    clear_variants(owner);
    remove_ui_fallbacks(owner);
    (*owner.cast_mut()).registry.clear_fallbacks();
    if (*s).reader.id != 0 {
        (*owner.cast_mut()).registry.remove((*s).reader.id);
    }
    free((*s).reader.face);
    (*s).reader = Handle::EMPTY;
    let second = (*s).custom.as_ref().is_some_and(|ui| ui.reader_second);
    if let Some(ui) = (*s).custom.as_mut() {
        ui.reader_second = false;
    }
    release_bank(s, second);
    assert!((*s).name.assign(b"", &METADATA));
    (*s).points = 0;
}
pub(crate) unsafe fn remove_ui_fallbacks(owner: *const Owner) {
    let s = state(owner);
    for &id in (*s).ui_ids.values() {
        (*owner.cast_mut()).registry.remove(id);
    }
    (*s).ui_ids.clear();
    for &face in (*s).ui.values() {
        free(face);
    }
    (*s).ui.clear();
}
pub(crate) unsafe fn destroy(owner: *const Owner) {
    publisher::close(owner);
    remove_custom_ui(owner);
    unload(owner);
    let s = state(owner);
    (*s).variants.release(&METADATA);
    (*s).ui_ids.release(&METADATA);
    (*s).ui.release(&METADATA);
    (*s).name.release(&METADATA);
    for source in &(*s).sources {
        for file in &source.files {
            xp_native_sd_handle_destroy(file.get().cast());
        }
    }
}
pub(crate) unsafe fn loaded(owner: *const Owner) -> bool {
    (*state(owner)).reader.id != 0
}
pub(crate) unsafe fn reader_name<'a>(owner: *const Owner) -> &'a CStr {
    (*state(owner)).name.cstr()
}
pub(crate) unsafe fn loaded_id(owner: *const Owner, name: &[u8]) -> i32 {
    let s = state(owner);
    if (*s).name.bytes() == name {
        (*s).reader.id
    } else {
        0
    }
}
use xp_core::font::vector_identity::{content_key, font_id};

unsafe fn source_key(s: *mut State) -> u32 {
    content_key(
        core::array::from_fn(|i| (*reader_bank(s))[i].size),
        |i, offset, dest| {
            let src = &(*reader_bank(s))[i];
            let start = offset as usize;
            if start > src.size as usize || dest.len() > src.size as usize - start {
                return false;
            }
            if start + dest.len() <= src.length {
                ptr::copy_nonoverlapping(src.bytes.add(start), dest.as_mut_ptr(), dest.len());
                return true;
            }
            let file = src.files[usize::from(src.active)].get().cast();
            src.streamed
                && xp_native_sd_file_seek(file, offset) != 0
                && xp_native_sd_file_read(file, dest.as_mut_ptr(), dest.len()) == dest.len() as i32
        },
    )
}
unsafe fn create(
    owner: *const Owner,
    id: impl FnOnce() -> i32,
    points: u8,
    cap: usize,
    max: u16,
    seed: bool,
) -> Option<Handle> {
    let s = state(owner);
    let sources = core::array::from_fn(|i| (*reader_bank(s))[i].view());
    register(
        owner,
        id(),
        points,
        cap,
        max,
        seed,
        sources,
        (*s).reader.face,
    )
}

#[allow(clippy::too_many_arguments)]
unsafe fn register(
    owner: *const Owner,
    id: i32,
    points: u8,
    cap: usize,
    max: u16,
    seed: bool,
    sources: [Source<'static>; 4],
    master: *mut c_void,
) -> Option<Handle> {
    let face = xp_native_sd_allocate(mem::size_of::<Font>(), 0).cast::<Font>();
    if face.is_null() {
        return None;
    }
    Font::initialize(
        face,
        sources,
        Heap,
        Evict {
            cleared: false,
            owner,
            active: face.cast(),
        },
    );
    if !master.is_null() {
        Font::share_faces(face, master.cast());
    }
    if !Font::load(face, u16::from(points), cap, max) {
        ptr::drop_in_place(face);
        xp_native_sd_free(face.cast(), false);
        return None;
    }
    if seed {
        Font::prewarm(face, Some(b" "), true);
    }
    if !(*owner.cast_mut())
        .registry
        .insert(Font::entry(face, id, points.into()))
    {
        ptr::drop_in_place(face);
        xp_native_sd_free(face.cast(), false);
        return None;
    }
    Some(Handle {
        face: face.cast(),
        id,
        used: 0,
    })
}
pub(crate) unsafe fn load(
    owner: *const Owner,
    family: &Family,
    points: u8,
    ui: [i32; 3],
    dirty: bool,
) -> bool {
    let s = state(owner);
    let name = family.name().to_bytes();
    let reader = (*s).reader;
    let same = !dirty && !reader.face.is_null() && loaded_id(owner, name) != 0;
    if same && (*s).points == points {
        return true;
    }
    let (cap, maximum) = if Heap.largest_psram() > 0 {
        (1024 * 1024, 4096)
    } else {
        (32 * 1024, 768)
    };
    if same {
        clear_variants(owner);
        (*owner.cast_mut()).registry.remove(reader.id);
        if Font::load(reader.face.cast(), u16::from(points), cap, maximum) {
            Font::prewarm(reader.face.cast(), Some(b" "), true);
            let id = font_id(name, source_key(s), points, false);
            if (*owner.cast_mut()).registry.insert(Font::entry(
                reader.face.cast(),
                id,
                points.into(),
            )) {
                (*s).reader.id = id;
                (*s).points = points;
                return true;
            }
        }
    }
    unload(owner);
    let mut shared = false;
    if let Some(ui) = (*s).custom.as_mut() {
        shared = !dirty
            && name.len() < ui.name.len()
            && ui.name[..name.len()] == *name
            && ui.name[name.len()] == 0;
        ui.reader_second = if shared { ui.ui_second } else { !ui.ui_second };
    }
    if !shared {
        open_sources(&mut *reader_bank(s), family);
    }
    let key = source_key(s);
    let reader = if (*reader_bank(s))[0].present {
        create(
            owner,
            || font_id(name, key, points, false),
            points,
            cap,
            maximum,
            true,
        )
    } else {
        None
    };
    let Some(reader) = reader else {
        unload(owner);
        return false;
    };
    (*s).reader = reader;
    assert!((*s).name.assign(name, &METADATA));
    (*s).points = points;
    if (*owner).builtin_ui[0].id == 0 {
        setup_ui_fallbacks(owner, ui);
    }
    true
}

pub(crate) unsafe fn setup_ui_fallbacks(owner: *const Owner, ui: [i32; 3]) {
    let s = state(owner);
    if !(*s).ui_ids.values().is_empty() || (*s).reader.face.is_null() {
        return;
    }
    let key = source_key(s);
    let name = (*s).name.bytes();
    for (id, size) in ui.into_iter().zip([8, 10, 12]) {
        if Heap.largest_psram() == 0 && Heap.free_internal() < 160 * 1024 {
            continue;
        }
        if let Some(fallback) = create(
            owner,
            || font_id(name, key, size, true),
            size,
            16 * 1024,
            384,
            false,
        ) {
            (*owner.cast_mut()).registry.set_fallback(id, fallback.id);
            assert!((*s).ui_ids.push(fallback.id, &METADATA).is_ok());
            assert!((*s).ui.push(fallback.face, &METADATA).is_ok());
        }
    }
}
unsafe fn load_variant(owner: *const Owner, id: i32, points: u8) -> bool {
    let s = state(owner);
    if let Some(h) = (*s).variants.values_mut().iter_mut().find(|h| h.id == id) {
        (*s).clock = (*s).clock.wrapping_add(1);
        h.used = (*s).clock;
        return true;
    }
    if (*s).variants.values().len() >= 5 {
        let i = (*s)
            .variants
            .values()
            .iter()
            .enumerate()
            .min_by_key(|(_, h)| h.used)
            .unwrap()
            .0;
        (*owner.cast_mut())
            .registry
            .remove((*s).variants.values()[i].id);
        free((*s).variants.remove(i).face);
    }
    let Some(mut h) = create(owner, || id, points, 64 * 1024, 512, true) else {
        return false;
    };
    (*s).clock = (*s).clock.wrapping_add(1);
    h.used = (*s).clock;
    assert!((*s).variants.push(h, &METADATA).is_ok());
    true
}
#[cfg(feature = "complex-shaping")]
pub(crate) unsafe fn shape_source(
    owner: *const Owner,
    id: i32,
    style: u8,
) -> Option<(physical::SourceView, u32)> {
    let s = state(owner);
    if !handles(s).any(|h| h.id == id && !h.face.is_null()) {
        return None;
    }
    let points = u32::from((*owner).registry.find(id)?.points);
    let sources = match (*s).custom.as_ref() {
        Some(ui) if ui.handles.iter().any(|h| h.id == id) => &*bank(s, ui.ui_second),
        _ => &*reader_bank(s),
    };
    let sources =
        publisher::sources(s, id).unwrap_or_else(|| core::array::from_fn(|i| sources[i].view()));
    let present = sources.iter().enumerate().fold(0, |mask, (i, s)| {
        mask | (u8::from(!matches!(s, Source::Missing)) << i)
    });
    let (index, _, _) = xp_core::font::vector::source(style & 3, present);
    let source = match sources[usize::from(index)] {
        Source::Missing => return None,
        Source::Resident(bytes) => physical::SourceView {
            mode: 1,
            data: bytes.as_ptr(),
            length: bytes.len() as u32,
            file: ptr::null_mut(),
            size: bytes.len() as u32,
        },
        Source::Stream { file, size, prefix } => physical::SourceView {
            mode: 2,
            data: prefix.as_ptr(),
            length: prefix.len() as u32,
            file: file.as_ptr(),
            size,
        },
    };
    Some((
        source,
        (points * xp_core::textm::FONT_RASTER_DPI * 64 + 36) / 72,
    ))
}
pub(crate) unsafe fn owns(owner: *const Owner, id: i32) -> bool {
    if publisher::identify(owner, id).is_some() {
        return true;
    }
    let reader = (*state(owner)).reader.id;
    reader != 0
        && (id == reader
            || (6..=72).any(|size| xp_core::sdfont::control::variant_id(reader, size) == id))
}
pub(crate) unsafe fn ensure(owner: *const Owner, id: i32) -> bool {
    if publisher::ensure(owner, id) {
        return true;
    }
    let reader = (*state(owner)).reader.id;
    reader != 0
        && (6..=72)
            .find(|&size| xp_core::sdfont::control::variant_id(reader, size) == id)
            .is_some_and(|size| load_variant(owner, id, size))
}
#[cfg(not(feature = "app-test"))]
pub(crate) unsafe fn companion_id(owner: *const Owner, id: i32) -> Option<i32> {
    if let Some(v) = publisher::companion_id(owner, id) {
        return Some(v);
    }
    let s = state(owner);
    if (*s).reader.id != id || id == 0 {
        return None;
    }
    let size = (((*s).points as f32 * 0.8 + 0.5) as u8).clamp(6, 72);
    Some(xp_core::sdfont::control::variant_id(id, size))
}
pub(crate) unsafe fn variant(owner: *const Owner, id: i32, scale: f32) -> i32 {
    if let Some(variant) = publisher::variant(owner, id, scale) {
        return variant;
    }
    let s = state(owner);
    if (*s).reader.id != id || id == 0 {
        return 0;
    }
    let points = ((*s).points as f32 * scale + 0.5) as i32;
    let points = points.clamp(6, 72) as u8;
    if points == (*s).points {
        return id;
    }
    let variant = xp_core::sdfont::control::variant_id(id, points);
    if load_variant(owner, variant, points) {
        variant
    } else {
        0
    }
}
pub(crate) unsafe fn clear(owner: *const Owner, id: i32, kind: ClearKind) {
    let s = state(owner);
    if let Some(handle) = handles(s).find(|h| h.id == id && !h.face.is_null()) {
        if !(*s).active.is_null()
            && (handle.face == (*s).reader.face
                || (*s)
                    .custom
                    .as_ref()
                    .is_some_and(|ui| ui.handles[0].face == handle.face))
        {
            return;
        }
        if handle.face != (*s).active.cast_mut() {
            Font::clear(handle.face.cast(), kind == ClearKind::Resident);
        }
    }
}
pub(crate) unsafe fn prewarm(owner: *const Owner, id: i32, request: Prewarm<'_>) -> i32 {
    if let Some(handle) = handles(state(owner)).find(|h| h.id == id && !h.face.is_null()) {
        Font::prewarm(
            handle.face.cast(),
            Some(request.text.to_bytes()),
            !request.accumulate,
        );
    }
    0
}

// Stream handles must not move while FreeType borrows them. Either client
// can leave first, so keep the second bank until its final borrower leaves.
#[repr(C)]
struct CustomUi {
    reader_second: bool,
    ui_second: bool,
    name: [u8; 128],
    sources: [SourceSlot; 4],
    handles: [Handle; 3],
}

unsafe fn bank(s: *mut State, second: bool) -> *mut [SourceSlot; 4] {
    if second {
        ptr::addr_of_mut!((*(*s).custom).sources)
    } else {
        ptr::addr_of_mut!((*s).sources)
    }
}

unsafe fn reader_bank(s: *mut State) -> *mut [SourceSlot; 4] {
    bank(s, (*s).custom.as_ref().is_some_and(|ui| ui.reader_second))
}

unsafe fn release_bank(s: *mut State, second: bool) {
    let ui = (*s).custom;
    let has_ui = !ui.is_null() && !(*ui).handles[0].face.is_null();
    if (has_ui && (*ui).ui_second == second)
        || (!(*s).reader.face.is_null() && reader_bank(s) == bank(s, second))
    {
        return;
    }
    for source in &mut *bank(s, second) {
        source.close();
    }
    if !ui.is_null() && !has_ui && !(*ui).reader_second {
        (*s).custom = ptr::null_mut();
        for source in &(*ui).sources {
            for file in &source.files {
                xp_native_sd_handle_destroy(file.get().cast());
            }
        }
        xp_native_sd_free(ui.cast(), false);
    }
}

pub(crate) unsafe fn invalidate_sources(owner: *const Owner) {
    if let Some(ui) = (*state(owner)).custom.as_mut() {
        ui.name.fill(0);
    }
}

unsafe fn open_sources(sources: &mut [SourceSlot; 4], family: &Family) {
    let mut path = [0; 160];
    for file in family.files() {
        let role = if file.style < 4 {
            usize::from(file.style)
        } else {
            0
        };
        if !sources[role].present && family.path(file, &mut path) {
            sources[role].open(CStr::from_ptr(path.as_ptr().cast()));
        }
    }
}

pub(crate) unsafe fn remove_custom_ui(owner: *const Owner) {
    let ui = (*state(owner)).custom;
    if ui.is_null() {
        return;
    }
    for handle in (*ui).handles.iter_mut().rev() {
        if !handle.face.is_null() {
            (*owner.cast_mut()).registry.remove(handle.id);
            free(handle.face);
            *handle = Handle::EMPTY;
        }
    }
    release_bank(state(owner), (*ui).ui_second);
}

/// # Safety
/// RenderLock excludes concurrent rasterization and registration changes.
#[no_mangle]
pub unsafe extern "C" fn xp_sd_ui_failed(owner: *const Owner) -> bool {
    let Some(ui) = (*state(owner)).custom.as_ref() else {
        return false;
    };
    ui.handles
        .iter()
        .any(|h| !h.face.is_null() && Font::failed(h.face.cast()))
}

pub(crate) unsafe fn custom_ui(owner: *const Owner, family: &Family, ids: [i32; 3]) -> bool {
    let s = state(owner);
    let mut ui = (*s).custom;
    if ui.is_null() {
        ui = xp_native_sd_allocate(mem::size_of::<CustomUi>(), 0).cast::<CustomUi>();
        if ui.is_null() {
            return false;
        }
        initialize_sources(ptr::addr_of_mut!((*ui).sources));
        ptr::addr_of_mut!((*ui).handles).write([Handle::EMPTY; 3]);
        ptr::addr_of_mut!((*ui).reader_second).write(false);
        (*s).custom = ui;
    }
    let name = family.name().to_bytes();
    let shared = loaded_id(owner, name) != 0;
    (*ui).ui_second = if shared {
        (*ui).reader_second
    } else {
        !(*ui).reader_second
    };
    ptr::addr_of_mut!((*ui).name).write([0; 128]);
    if name.len() < 128 {
        (&mut (*ui).name)[..name.len()].copy_from_slice(name);
    }
    let slots = bank(s, (*ui).ui_second);
    if !shared {
        open_sources(&mut *slots, family);
    }
    for (i, id) in ids.into_iter().enumerate() {
        let sources = core::array::from_fn(|j| (*slots)[j].view());
        let Some(handle) = register(
            owner,
            id,
            [8, 10, 12][i],
            64 * 1024,
            512,
            true,
            sources,
            (*ui).handles[0].face,
        ) else {
            return false;
        };
        (*ui).handles[i] = handle;
        if xp_sd_ui_failed(owner) {
            return false;
        }
    }
    true
}
