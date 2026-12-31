//! Stable session storage for the reader frame, prewarm and reusable strips.
#[path = "render_resources/logging.rs"]
pub(crate) mod logging;
#[path = "render_resources/physical.rs"]
pub(crate) mod physical;
#[path = "render_resources/renderer.rs"]
pub(crate) mod renderer;
#[cfg(feature = "reader-strips")]
#[path = "render_resources/replay.rs"]
pub(crate) mod replay;
#[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
extern crate alloc;
use crate::app::{abi, resources::Buffer};
#[cfg(feature = "reader-strips")]
use core::mem::MaybeUninit;
use core::{
    cell::{Cell, RefCell, UnsafeCell},
    marker::PhantomPinned,
    pin::Pin,
    ptr,
};

#[repr(C)]
pub(crate) struct FontScan {
    pub(crate) owner: *const core::ffi::c_void,
    pub(crate) active: bool,
}
impl FontScan {
    pub(crate) const EMPTY: Self = Self {
        owner: ptr::null(),
        active: false,
    };
}
const _: () = assert!(core::mem::size_of::<FontScan>() == 2 * core::mem::size_of::<usize>());

/// Physical callbacks must not retain a Rust reference or move scope storage.
pub(crate) trait PhysicalResources {
    unsafe fn prewarm_begin(&self, storage: *mut FontScan, owner: abi::FontOwner) -> bool;
    unsafe fn prewarm_finish(&self, storage: *mut FontScan);
    unsafe fn prewarm_drop(&self, storage: *mut FontScan);
    #[cfg_attr(not(feature = "reader-strips"), allow(dead_code))]
    fn detach_source(&self);
    #[cfg_attr(not(feature = "reader-strips"), allow(dead_code))]
    fn clear_window(&self);
    fn release_images(&self);
}

#[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
pub(in crate::app::epub) struct PageFontScan<'a> {
    leaves: &'a super::abi::XpEpubLeaves,
    scan: FontScan,
    temporary_sd: Option<i32>,
}
#[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
impl<'a> PageFontScan<'a> {
    /// Whether an SD font holds glyph pixels now, possibly those of another page.
    pub(in crate::app::epub) unsafe fn sd_pixels(
        owner: *const crate::font_registry::Owner,
        font: i32,
    ) -> Option<bool> {
        crate::font_sd::control(owner).face(font).map(|face| {
            (0..4).any(|style| {
                face.parsed()
                    .style(style)
                    .is_some_and(|s| !s.metadata_only && s.bitmap_used != 0)
            })
        })
    }

    pub(in crate::app::epub) unsafe fn reader(
        leaves: &'a super::abi::XpEpubLeaves,
        resources: &abi::Resources,
        body: Option<(&[u8], i32, i32, i32)>,
    ) -> Option<Self> {
        let empty = || Self {
            leaves,
            scan: FontScan::EMPTY,
            temporary_sd: None,
        };
        let Some((bytes, font, x, y)) = body else {
            return Some(empty());
        };
        // A resident mini can belong to another page: the idle prewarm fills it for the next one.
        // Always scan this page. A mini that covers it already is kept without a card read.
        // Without a mini (return from a definition) the refill ends with the pixel copy.
        let owner = resources.font_owner.get().cast();
        let temporary_sd = (Self::sd_pixels(owner, font) == Some(false)).then_some(font);
        Self::scan_body(leaves, resources, bytes, font, x, y, temporary_sd)
    }

    unsafe fn scan_body(
        leaves: &'a super::abi::XpEpubLeaves,
        resources: &abi::Resources,
        bytes: &[u8],
        font: i32,
        x: i32,
        y: i32,
        temporary_sd: Option<i32>,
    ) -> Option<Self> {
        // Build the result in the slot of the caller. A copy would lie under the page scan.
        let mut out = Some(Self {
            leaves,
            scan: FontScan::EMPTY,
            temporary_sd: None,
        });
        let scope = out.as_mut()?;
        if !leaves.font_begin(&mut scope.scan, resources.font_owner) {
            return None;
        }
        scope.temporary_sd = temporary_sd;
        let status = crate::page_render::direct::paint_current(bytes, font, x, y, 0);
        leaves.font_finish(&mut scope.scan);
        if status != 0 {
            return None;
        }
        out
    }
}

#[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
impl Drop for PageFontScan<'_> {
    fn drop(&mut self) {
        let owner = self.scan.owner.cast();
        unsafe {
            self.leaves.font_end(&mut self.scan);
            // Normal frame cleanup may retain minis. A selector refill ends with the pixel copy.
            if let Some(font) = self.temporary_sd {
                crate::font_sd::clear(owner, font, xp_core::font::runtime::ClearKind::Resident);
            }
        }
    }
}

#[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
pub(super) struct RegisteredFonts<'a> {
    owner: &'a crate::font_registry::Owner,
    seen: u32,
    pub(super) hash: u32,
}

#[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
impl<'a> RegisteredFonts<'a> {
    pub(super) fn new(
        owner: &'a crate::font_registry::Owner,
        _lease: &'a crate::font_runtime::FontReadLease,
        hash: u32,
    ) -> Self {
        Self {
            owner,
            seen: 0,
            hash,
        }
    }

    fn add(&mut self, value: u32) {
        self.hash = (self.hash ^ value).wrapping_mul(16_777_619);
    }

    /// # Safety
    /// The lease must belong to this owner. RenderLock must exclude other
    /// access to the SD control and keep all registered face slots live.
    pub(super) unsafe fn include(&mut self, mut id: i32, page_slots: bool) -> Option<()> {
        const _: () = assert!(xp_core::font::loaded::CAPACITY <= u32::BITS as usize);
        let registry = &self.owner.registry;
        while let Some(index) = (0..registry.len()).find(|&i| registry.at(i).unwrap().id == id) {
            if self.seen & (1 << index) != 0 {
                break;
            }
            self.seen |= 1 << index;
            let entry = registry.at(index)?;
            self.add(entry.id as u32);
            self.add(u32::from(entry.points));
            self.add(entry.fallback as u32);
            if let Some(face) = crate::font_sd::control(self.owner).face(id) {
                let mut file = 0;
                if !crate::font_sd::xp_native_sd_source_identity(face.path().as_ptr(), &mut file) {
                    return None;
                }
                self.add(xp_core::crc32(face.path().to_bytes()));
                self.add(file);
                self.add(face.parsed().content_hash());
            } else if page_slots {
                for slot in entry.slots {
                    self.add(slot.as_ref().copied().unwrap_or(ptr::null()) as usize as u32);
                }
            } else {
                // Built-in toolbar faces have fixed registry IDs. The style slots select the available cuts.
                for slot in entry.slots {
                    self.add(u32::from(slot.as_ref().is_some_and(|face| !face.is_null())));
                }
            }
            if entry.fallback == 0 {
                break;
            }
            id = entry.fallback;
        }
        Some(())
    }
}

// SD mini descriptors move during prewarm. Only the files and styles selected by
// this page, including its possible fallback faces, belong in the receipt.
#[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
#[inline(never)]
pub(super) unsafe fn font_identity(
    leaves: &super::abi::XpEpubLeaves,
    resources: &abi::Resources,
    bytes: &[u8],
    font: i32,
) -> Option<u32> {
    let owner = resources
        .font_owner
        .get()
        .cast::<crate::font_registry::Owner>();
    let lease = crate::font_runtime::FontReadLease::acquire(owner)?;
    let settings = leaves.settings(resources.font_owner, false);
    let family = xp_core::crc32(settings.font_family.bytes()?);
    let mut identity = RegisteredFonts::new(&*owner, &lease, family);
    identity.add(u32::from(settings.font_size));
    identity.include(font, true)?;
    let page = xp_core::page::Page::open(bytes).ok()?;
    for i in 0..page.element_count() {
        let element = page.element(i).ok()?;
        match element.tag().ok()? {
            1 => {
                let line = element.line().ok()?;
                identity.include(line.block_font(font).ok()?, true)?;
                if let Some(variants) = line.fonts().ok()? {
                    for id in variants.into_iter().filter(|id| *id != 0) {
                        identity.include(id, true)?;
                    }
                }
            }
            4 => identity.include(element.record().ok()?.values[2] as i32, true)?,
            _ => {}
        }
    }
    Some(identity.hash)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scan {
    Closed,
    Scanning,
    Ended,
}

struct Prewarm {
    storage: UnsafeCell<FontScan>,
    state: Cell<Scan>,
}
impl Prewarm {
    unsafe fn initialize(out: *mut Self) {
        out.write(Self {
            storage: UnsafeCell::new(FontScan::EMPTY),
            state: Cell::new(Scan::Closed),
        });
    }
    fn storage(&self) -> *mut FontScan {
        self.storage.get().cast()
    }
    fn begin(&self, physical: &dyn PhysicalResources, owner: abi::FontOwner) -> bool {
        assert!(self.state.get() == Scan::Closed);
        if !unsafe { physical.prewarm_begin(self.storage(), owner) } {
            return false;
        }
        self.state.set(Scan::Scanning);
        true
    }
    fn finish_scan(&self, physical: &dyn PhysicalResources) {
        assert!(self.state.get() == Scan::Scanning);
        unsafe { physical.prewarm_finish(self.storage()) };
        self.state.set(Scan::Ended);
    }
    fn close(&self, physical: &dyn PhysicalResources) {
        if self.state.get() != Scan::Closed {
            unsafe { physical.prewarm_drop(self.storage()) };
            self.state.set(Scan::Closed);
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum PlaneBuffer {
    Lsb,
    Msb,
    Scratch,
}

// A field borrow ends before any allocator or physical callback.
struct Slot(RefCell<Option<Buffer>>);
impl Slot {
    fn empty() -> Self {
        Self(RefCell::new(None))
    }
    fn pointer(&self) -> *mut u8 {
        self.0
            .borrow()
            .as_ref()
            .map_or(ptr::null_mut(), Buffer::as_ptr)
    }
    fn allocate(&self, resources: &'static abi::Resources, bytes: usize) -> bool {
        let buffer = Buffer::allocate(resources, abi::MEMORY_DEFAULT, bytes);
        if let Some(buffer) = &buffer {
            // Native makeUniqueNoThrow<T[]> value-initializes these reservations.
            unsafe { buffer.as_ptr().write_bytes(0, bytes) };
        }
        let success = buffer.is_some();
        let old = self.0.replace(buffer);
        drop(old);
        success
    }
    #[cfg(feature = "reader-strips")]
    fn ensure(&self, resources: &'static abi::Resources, bytes: usize) -> bool {
        !self.pointer().is_null() || self.allocate(resources, bytes)
    }
    fn release(&self) {
        let old = self.0.take();
        drop(old);
    }
}

#[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
#[derive(Clone, Copy)]
pub(super) struct StatusReading {
    pub(super) auto_rate: u8,
    pub(super) clock: [u8; 9],
    pub(super) battery: u16,
    pub(super) charging: u8,
    pub(super) clock_valid: u8,
}

#[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
const _: () = assert!(core::mem::size_of::<StatusReading>() == 14);

#[cfg(all(
    feature = "display-uc8253",
    not(feature = "reader-strips"),
    not(feature = "app-test")
))]
#[derive(Clone, Copy, Default)]
#[repr(C)]
pub(in crate::app) struct ActionLabels {
    pub(in crate::app) messages: [*const u8; 2],
    pub(in crate::app) progress: [u8; 2],
}

#[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
#[derive(Clone, Copy)]
pub(super) struct PageReceipt {
    pub(super) messages: [*const u8; 2],
    pub(super) progress: [u8; 2],
    pub(super) sample: StatusReading,
    pub(super) counters: Option<StatusCounters>,
    pub(super) images: Option<ImageReceipt>,
    pub(super) source_crc: u32,
    pub(super) status_crc: u32,
    pub(super) font_identity: u32,
    pub(super) font: i32,
    pub(super) left: i16,
    pub(super) top: i16,
    pub(super) status_top: i16,
    pub(super) display: PageDisplay,
}

#[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
impl PageReceipt {
    pub(super) unsafe fn matches(
        &self,
        leaves: &super::abi::XpEpubLeaves,
        resources: &abi::Resources,
        bytes: &[u8],
    ) -> bool {
        xp_core::crc32(bytes) == self.source_crc
            && font_identity(leaves, resources, bytes, self.font) == Some(self.font_identity)
    }

    pub(super) unsafe fn scan<'a>(
        &self,
        leaves: &'a super::abi::XpEpubLeaves,
        resources: &abi::Resources,
        bytes: &[u8],
    ) -> Option<PageFontScan<'a>> {
        if !self.matches(leaves, resources, bytes) {
            return None;
        }
        PageFontScan::scan_body(
            leaves,
            resources,
            bytes,
            self.font,
            self.left.into(),
            self.top.into(),
            None,
        )
    }
}

#[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
#[derive(Clone, Copy)]
pub(super) struct PageDisplay(u8);

#[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
impl PageDisplay {
    pub(super) fn new(orientation: u8, text_aa: bool, clean_base: bool, link_note: u8) -> Self {
        debug_assert!(orientation < 4 && link_note <= 4);
        Self(
            orientation | (u8::from(text_aa) << 2) | (u8::from(clean_base) << 3) | (link_note << 4),
        )
    }
    pub(super) fn orientation(self) -> u8 {
        self.0 & 3
    }
    pub(super) fn text_aa(self) -> bool {
        self.0 & 4 != 0
    }
    pub(super) fn link_note(self) -> u8 {
        self.0 >> 4
    }
    pub(super) fn clean_base(self) -> bool {
        self.0 & 8 != 0
    }
}

#[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
#[derive(Clone, Copy)]
pub(super) struct ImageReceipt {
    pub(super) omitted: bool,
    pub(super) fingerprint: u32,
    pub(super) dither: bool,
    pub(super) mixed: bool,
}

#[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
#[derive(Clone, Copy)]
pub(super) struct StatusCounters {
    pub(super) page: u16,
    pub(super) pages: u16,
    pub(super) book_progress: f32,
    pub(super) y_offset: i16,
    pub(super) building: bool,
    pub(super) bookmarked: u8,
}

// Keep the reader allocation unchanged on the shared X3/X4 image.
#[repr(u32)]
#[derive(Clone, Copy)]
enum FrameUse {
    Idle,
    Drawing {
        times: [u32; 10],
        page: PageGeometry,
    },
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    Presented(PageReceipt),
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    Overlay(PageReceipt),
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    PercentUnderlay(PageReceipt),
}

struct Frame {
    #[cfg(not(feature = "band-only"))]
    lsb: Slot,
    #[cfg(not(feature = "band-only"))]
    msb: Slot,
    scratch: Slot,
    borrowed_scratch: Cell<*mut u8>,
    prewarm: Prewarm,
    usage: Cell<FrameUse>,
    #[cfg(feature = "reader-strips")]
    strips: StripFrame,
}

#[derive(Clone, Copy)]
pub(crate) struct PageGeometry {
    pub(crate) arena: *const u8,
    pub(crate) length: usize,
    pub(crate) font: i32,
    pub(crate) left: i32,
    pub(crate) top: i32,
    #[cfg_attr(not(feature = "reader-strips"), allow(dead_code))]
    pub(crate) status_top: i32,
    pub(crate) images: bool,
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    pub(crate) placeholder_sent: bool,
    #[cfg_attr(not(feature = "reader-strips"), allow(dead_code))]
    pub(crate) inverted: bool,
}
impl PageGeometry {
    pub(crate) const EMPTY: Self = Self {
        arena: ptr::null(),
        length: 0,
        font: 0,
        left: 0,
        top: 0,
        status_top: 0,
        images: false,
        #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
        placeholder_sent: false,
        inverted: false,
    };
}

#[cfg(feature = "reader-strips")]
struct StripFrame {
    plan: Cell<MaybeUninit<crate::page_render::Plan>>,
    source: UnsafeCell<MaybeUninit<crate::display_source::DisplaySource>>,
    committed_rows: Cell<u16>,
}
#[cfg(feature = "reader-strips")]
impl StripFrame {
    unsafe fn initialize(out: *mut Self) {
        ptr::addr_of_mut!((*out).plan).write(Cell::new(MaybeUninit::uninit()));
        ptr::addr_of_mut!((*out).source).write(UnsafeCell::new(MaybeUninit::uninit()));
        ptr::addr_of_mut!((*out).committed_rows).write(Cell::new(0));
    }
}
impl Frame {
    unsafe fn initialize(out: *mut Self) {
        #[cfg(not(feature = "band-only"))]
        {
            ptr::addr_of_mut!((*out).lsb).write(Slot::empty());
            ptr::addr_of_mut!((*out).msb).write(Slot::empty());
        }
        ptr::addr_of_mut!((*out).scratch).write(Slot::empty());
        ptr::addr_of_mut!((*out).borrowed_scratch).write(Cell::new(ptr::null_mut()));
        Prewarm::initialize(ptr::addr_of_mut!((*out).prewarm));
        ptr::addr_of_mut!((*out).usage).write(Cell::new(FrameUse::Idle));
        #[cfg(feature = "reader-strips")]
        StripFrame::initialize(ptr::addr_of_mut!((*out).strips));
    }
    fn active(&self) -> bool {
        matches!(self.usage.get(), FrameUse::Drawing { .. })
    }
    fn times(&self) -> [u32; 10] {
        match self.usage.get() {
            FrameUse::Drawing { times, .. } => times,
            _ => unreachable!("reader timing requires an active frame"),
        }
    }
    fn page(&self) -> PageGeometry {
        match self.usage.get() {
            FrameUse::Drawing { page, .. } => page,
            _ => unreachable!("reader geometry requires an active frame"),
        }
    }
    fn set_page(&self, page: PageGeometry) {
        self.usage.set(FrameUse::Drawing {
            times: self.times(),
            page,
        });
    }
    #[cfg(not(feature = "band-only"))]
    fn buffer(&self, buffer: PlaneBuffer) -> &Slot {
        match buffer {
            PlaneBuffer::Lsb => &self.lsb,
            PlaneBuffer::Msb => &self.msb,
            PlaneBuffer::Scratch => &self.scratch,
        }
    }
}

#[cfg(feature = "reader-strips")]
#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq)]
enum PlanPhase {
    Idle,
    Recording,
    Replay,
}

#[cfg(feature = "reader-strips")]
struct Strips {
    scratch: Slot,
    commands: Slot,
    bounds: Slot,
    image_window: Slot,
    source_loan: Cell<bool>,
    plan_phase: Cell<PlanPhase>,
    window_loan: Cell<bool>,
}
#[cfg(feature = "reader-strips")]
impl Strips {
    const ROWS: usize = 80;
    const SCRATCH_BYTES: usize = 100 * Self::ROWS;
    const COMMAND_BYTES: usize = 16 * 1024;
    const MAX_ELEMENTS: usize = 512;
    const BOUNDS_BYTES: usize = Self::MAX_ELEMENTS * 8;
    const IMAGE_BYTES: usize = 4096;

    unsafe fn initialize(out: *mut Self) {
        ptr::addr_of_mut!((*out).scratch).write(Slot::empty());
        ptr::addr_of_mut!((*out).commands).write(Slot::empty());
        ptr::addr_of_mut!((*out).bounds).write(Slot::empty());
        ptr::addr_of_mut!((*out).image_window).write(Slot::empty());
        ptr::addr_of_mut!((*out).source_loan).write(Cell::new(false));
        ptr::addr_of_mut!((*out).plan_phase).write(Cell::new(PlanPhase::Idle));
        ptr::addr_of_mut!((*out).window_loan).write(Cell::new(false));
    }
    fn loaned(&self) -> bool {
        self.source_loan.get() || self.plan_phase.get() != PlanPhase::Idle || self.window_loan.get()
    }
    fn release_idle(&self) -> bool {
        if self.loaned() {
            return false;
        }
        let held = [
            &self.scratch,
            &self.commands,
            &self.bounds,
            &self.image_window,
        ]
        .iter()
        .any(|slot| !slot.pointer().is_null());
        self.scratch.release();
        self.commands.release();
        self.bounds.release();
        self.image_window.release();
        held
    }
    fn prepare(&self, resources: &'static abi::Resources, stride: usize, images: bool) -> bool {
        if self.loaned() || !matches!(stride, 99 | 100) {
            return false;
        }
        // Native admission tries every missing reservation before testing success.
        let scratch = self.scratch.ensure(resources, Self::SCRATCH_BYTES);
        let commands = self.commands.ensure(resources, Self::COMMAND_BYTES);
        let bounds = self.bounds.ensure(resources, Self::BOUNDS_BYTES);
        let image = !images || self.image_window.ensure(resources, Self::IMAGE_BYTES);
        if scratch && commands && bounds && image {
            return true;
        }
        self.release_idle();
        false
    }
}

#[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
#[derive(Default)]
pub(crate) struct Highlights(alloc::vec::Vec<[i16; 4]>);
#[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
impl Highlights {
    pub(super) fn add(&mut self, x: i32, y: i32, w: i32, h: i32) -> bool {
        // Clamp to the longest logical panel edge before narrowing.
        let edge = super::band_geometry::BandGeometry::current().width as i32;
        let left = x.clamp(0, edge);
        let top = y.clamp(0, edge);
        let right = x.saturating_add(w).clamp(0, edge);
        let bottom = y.saturating_add(h).clamp(0, edge);
        if right <= left || bottom <= top {
            return true;
        }
        if let Some(last) = self.0.last_mut() {
            if last[1] as i32 == top
                && last[3] as i32 == bottom
                && last[0] as i32 <= right
                && last[2] as i32 >= left
            {
                last[0] = last[0].min(left as i16);
                last[2] = last[2].max(right as i16);
                return true;
            }
        }
        if self.0.try_reserve(1).is_err() {
            return false;
        }
        self.0
            .push([left as i16, top as i16, right as i16, bottom as i16]);
        true
    }

    fn bottom(&self) -> i32 {
        self.0.iter().map(|r| i32::from(r[3])).max().unwrap_or(0)
    }

    fn copy(&self) -> Option<Self> {
        let mut copy = alloc::vec::Vec::new();
        copy.try_reserve_exact(self.0.len()).ok()?;
        copy.extend_from_slice(&self.0);
        Some(Self(copy))
    }

    unsafe fn paint(&self, target: &xp_core::glyph::GlyphTarget) {
        if self.0.is_empty() {
            return;
        }
        let bytes = core::slice::from_raw_parts_mut(target.buffer, target.buffer_len as usize);
        if let Some(mut surface) = xp_core::glyph::Surface::new(target, bytes) {
            for &[l, t, r, b] in &self.0 {
                surface.shade(l.into(), t.into(), (r - l).into(), (b - t).into());
            }
        }
    }
}

#[cfg(feature = "paired-gray")]
struct GrayStorage {
    data: core::cell::Cell<*mut u8>,
    capacity: core::cell::Cell<usize>,
}
#[cfg(feature = "paired-gray")]
impl GrayStorage {
    fn reserve(&self, bytes: usize) -> Option<core::ptr::NonNull<u8>> {
        if bytes > self.capacity.get() {
            self.release();
            // ESP-IDF MALLOC_CAP_SPIRAM | MALLOC_CAP_8BIT. Never fall back to internal RAM.
            let data = core::ptr::NonNull::new(crust_sys::allocate_psram(bytes))?;
            self.capacity.set(bytes);
            self.data.set(data.as_ptr());
        }
        core::ptr::NonNull::new(self.data.get())
    }
    fn release(&self) {
        let data = self.data.replace(core::ptr::null_mut());
        self.capacity.set(0);
        if !data.is_null() {
            // SAFETY: reserve owns this PSRAM block. The swap above retires its only handle.
            unsafe { crust_sys::release_psram(data) };
        }
    }
}
#[cfg(feature = "paired-gray")]
impl Drop for GrayStorage {
    fn drop(&mut self) {
        self.release();
    }
}

pub(crate) struct PageResources {
    #[cfg(feature = "paired-gray")]
    gray_storage: GrayStorage,
    frame: Frame,
    #[cfg(feature = "reader-strips")]
    strips: Strips,
    idle_prewarm: Prewarm,
    pinned: PhantomPinned,
}
impl PageResources {
    /// Initialize directly in the session allocation, before publication.
    ///
    /// # Safety
    /// `out` is aligned, writable, uninitialized storage for Self. After this call
    /// it must be pinned before use and dropped before its allocation is released.
    pub(crate) unsafe fn initialize(out: *mut Self) {
        #[cfg(feature = "paired-gray")]
        ptr::addr_of_mut!((*out).gray_storage).write(GrayStorage {
            data: core::cell::Cell::new(core::ptr::null_mut()),
            capacity: core::cell::Cell::new(0),
        });
        Frame::initialize(ptr::addr_of_mut!((*out).frame));
        #[cfg(feature = "reader-strips")]
        Strips::initialize(ptr::addr_of_mut!((*out).strips));
        Prewarm::initialize(ptr::addr_of_mut!((*out).idle_prewarm));
        ptr::addr_of_mut!((*out).pinned).write(PhantomPinned);
    }
    pub(crate) fn close(self: Pin<&Self>, physical: &dyn PhysicalResources) {
        assert!(!self.frame.active());
        assert!(self.frame.prewarm.state.get() == Scan::Closed);
        #[cfg(feature = "reader-strips")]
        {
            assert!(!self.strips.loaned());
            self.strips.release_idle();
        }
        #[cfg(feature = "paired-gray")]
        self.gray_storage.release();
        self.idle_prewarm.close(physical);
    }
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    pub(super) fn remember(&self, receipt: PageReceipt) {
        assert!(!self.frame.active());
        self.frame.usage.set(FrameUse::Presented(receipt));
    }
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    pub(super) fn receipt(&self) -> Option<PageReceipt> {
        match self.frame.usage.get() {
            FrameUse::Presented(receipt)
            | FrameUse::Overlay(receipt)
            | FrameUse::PercentUnderlay(receipt) => Some(receipt),
            _ => None,
        }
    }
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    pub(super) fn restored_percent(&self) -> bool {
        matches!(self.frame.usage.get(), FrameUse::PercentUnderlay(_))
    }
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    pub(super) fn mark_restored_percent(&self) {
        if let Some(receipt) = self.receipt() {
            self.frame.usage.set(FrameUse::PercentUnderlay(receipt));
        }
    }
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    pub(super) fn overlay_backing(&self) -> bool {
        matches!(self.frame.usage.get(), FrameUse::Overlay(_))
    }
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    pub(super) fn set_overlay_backing(&self, from_source: bool) {
        if let Some(r) = self.receipt() {
            self.frame.usage.set(if from_source {
                FrameUse::Overlay(r)
            } else {
                FrameUse::Presented(r)
            });
        }
    }
    pub(crate) fn geometry(self: Pin<&Self>) -> PageGeometry {
        assert!(self.frame.active());
        self.frame.page()
    }
    #[cfg(feature = "reader-strips")]
    pub(crate) fn plan_loan(
        self: Pin<&Self>,
    ) -> Option<(*mut crate::page_render::Plan, *mut u8, bool)> {
        assert!(self.frame.active());
        let phase = self.strips.plan_phase.get();
        (phase != PlanPhase::Idle).then(|| {
            (
                self.frame.strips.plan.as_ptr().cast(),
                self.strips.bounds.pointer(),
                phase == PlanPhase::Recording,
            )
        })
    }
    pub(crate) fn begin_frame<'a>(
        self: Pin<&'a Self>,
        arena: &'a [u8],
        physical: &'a dyn PhysicalResources,
    ) -> FrameLease<'a> {
        assert!(!self.frame.active());
        assert!(self.idle_prewarm.state.get() == Scan::Closed);
        self.frame.usage.set(FrameUse::Drawing {
            times: [0; 10],
            page: PageGeometry {
                arena: arena.as_ptr(),
                length: arena.len(),
                ..PageGeometry::EMPTY
            },
        });
        #[cfg(feature = "reader-strips")]
        self.frame.strips.committed_rows.set(0);
        FrameLease {
            #[cfg(feature = "complex-shaping")]
            _shape: crate::font_shape::Scope::begin(),
            owner: self,
            arena,
            physical,
        }
    }
    pub(crate) fn begin_idle_prewarm<'a>(
        self: Pin<&'a Self>,
        physical: &'a dyn PhysicalResources,
        owner: abi::FontOwner,
    ) -> Option<PrewarmLease<'a>> {
        assert!(!self.frame.active());
        self.idle_prewarm
            .begin(physical, owner)
            .then_some(PrewarmLease {
                #[cfg(feature = "complex-shaping")]
                _shape: crate::font_shape::Scope::begin(),
                owner: self,
                physical,
            })
    }
    #[cfg(feature = "reader-strips")]
    pub(crate) fn prepare_strips(
        self: Pin<&Self>,
        resources: &'static abi::Resources,
        stride: usize,
        images: bool,
    ) -> bool {
        if !self.frame.borrowed_scratch.get().is_null() {
            return false;
        }
        self.strips.prepare(resources, stride, images)
    }
    #[cfg(feature = "reader-strips")]
    pub(crate) fn release_idle_strips(self: Pin<&Self>) -> bool {
        if !self.frame.borrowed_scratch.get().is_null() {
            return false;
        }
        self.strips.release_idle()
    }
}
impl Drop for PageResources {
    fn drop(&mut self) {
        assert!(!self.frame.active());
        assert!(self.frame.prewarm.state.get() == Scan::Closed);
        #[cfg(feature = "reader-strips")]
        {
            assert!(!self.strips.loaned());
            self.strips.release_idle();
        }
        assert!(self.idle_prewarm.state.get() == Scan::Closed);
    }
}

pub(crate) struct PrewarmLease<'a> {
    #[cfg(feature = "complex-shaping")]
    _shape: crate::font_shape::Scope,
    owner: Pin<&'a PageResources>,
    physical: &'a dyn PhysicalResources,
}
impl PrewarmLease<'_> {
    pub(crate) fn finish_scan(&self) {
        self.owner.idle_prewarm.finish_scan(self.physical);
    }
}
impl Drop for PrewarmLease<'_> {
    fn drop(&mut self) {
        self.owner.idle_prewarm.close(self.physical);
    }
}

pub(crate) struct FrameLease<'a> {
    #[cfg(feature = "complex-shaping")]
    _shape: crate::font_shape::Scope,
    owner: Pin<&'a PageResources>,
    arena: &'a [u8],
    physical: &'a dyn PhysicalResources,
}
impl FrameLease<'_> {
    pub(crate) fn configure(&self, mut geometry: PageGeometry) {
        #[cfg(feature = "reader-strips")]
        assert!(!self.owner.strips.loaned());
        geometry.arena = self.arena.as_ptr();
        geometry.length = self.arena.len();
        self.owner.frame.set_page(geometry);
    }
    pub(crate) fn allocate(
        &self,
        resources: &'static abi::Resources,
        buffer: PlaneBuffer,
        bytes: usize,
    ) -> bool {
        #[cfg(feature = "band-only")]
        {
            matches!(buffer, PlaneBuffer::Scratch)
                && self.owner.frame.scratch.allocate(resources, bytes)
        }
        #[cfg(not(feature = "band-only"))]
        self.owner.frame.buffer(buffer).allocate(resources, bytes)
    }
    pub(crate) fn buffer(&self, buffer: PlaneBuffer) -> *mut u8 {
        let frame = &self.owner.frame;
        if matches!(buffer, PlaneBuffer::Scratch) && !frame.borrowed_scratch.get().is_null() {
            frame.borrowed_scratch.get()
        } else {
            #[cfg(feature = "band-only")]
            match buffer {
                PlaneBuffer::Scratch => frame.scratch.pointer(),
                PlaneBuffer::Lsb | PlaneBuffer::Msb => ptr::null_mut(),
            }
            #[cfg(not(feature = "band-only"))]
            frame.buffer(buffer).pointer()
        }
    }
    pub(crate) fn begin_prewarm(&self, owner: abi::FontOwner) -> bool {
        self.owner.frame.prewarm.begin(self.physical, owner)
    }
    pub(crate) fn finish_scan(&self) {
        self.owner.frame.prewarm.finish_scan(self.physical);
    }
    #[cfg(feature = "reader-strips")]
    pub(crate) fn borrow_scratch(&self) -> bool {
        let pointer = self.owner.strips.scratch.pointer();
        self.owner.frame.borrowed_scratch.set(pointer);
        !pointer.is_null()
    }
    #[cfg(feature = "reader-strips")]
    pub(crate) fn source_installed(&self, installed: bool) {
        assert!(!self.owner.strips.source_loan.get());
        self.owner.strips.source_loan.set(installed);
    }
    #[cfg(feature = "reader-strips")]
    pub(crate) fn record_begin(&self) {
        let owner = self.owner;
        assert!(!owner.strips.commands.pointer().is_null());
        assert!(!owner.strips.bounds.pointer().is_null());
        owner
            .frame
            .strips
            .plan
            .set(MaybeUninit::new(crate::page_render::Plan {
                storage: owner.strips.commands.pointer().cast(),
                capacity_bytes: Strips::COMMAND_BYTES,
                count: 0,
                valid: 0,
            }));
        owner.strips.plan_phase.set(PlanPhase::Recording);
    }
    #[cfg(feature = "reader-strips")]
    pub(crate) fn record_end(&self) -> bool {
        assert!(self.owner.strips.plan_phase.get() == PlanPhase::Recording);
        let plan = self
            .owner
            .frame
            .strips
            .plan
            .as_ptr()
            .cast::<crate::page_render::Plan>();
        let valid = unsafe { (*plan).valid } != 0;
        self.owner.strips.plan_phase.set(if valid {
            PlanPhase::Replay
        } else {
            PlanPhase::Idle
        });
        valid
    }
    #[cfg(feature = "reader-strips")]
    pub(crate) fn clear_plan(&self) {
        self.owner.strips.plan_phase.set(PlanPhase::Idle);
    }
    #[cfg(feature = "reader-strips")]
    pub(crate) fn window_installed(&self) {
        self.owner.strips.window_loan.set(true);
    }
}
impl Drop for FrameLease<'_> {
    fn drop(&mut self) {
        let frame = &self.owner.frame;
        frame.scratch.release();
        #[cfg(not(feature = "band-only"))]
        {
            frame.msb.release();
            frame.lsb.release();
        }
        #[cfg(feature = "reader-strips")]
        {
            let strips = &self.owner.strips;
            if strips.source_loan.get() {
                self.physical.detach_source();
            }
            strips.source_loan.set(false);
            frame.borrowed_scratch.set(ptr::null_mut());
            strips.plan_phase.set(PlanPhase::Idle);
            self.physical.clear_window();
            strips.window_loan.set(false);
        }
        frame.prewarm.close(self.physical);
        self.physical.release_images();
        frame.usage.set(FrameUse::Idle);
    }
}

#[cfg(all(target_pointer_width = "32", not(feature = "reader-strips")))]
const _: () = {
    let removed = if cfg!(feature = "band-only") {
        2 * core::mem::size_of::<Slot>()
    } else {
        0
    };
    assert!(
        core::mem::size_of::<PageResources>()
            == 160 - removed + if cfg!(feature = "paired-gray") { 8 } else { 0 }
    );
};
