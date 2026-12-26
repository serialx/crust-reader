//! Execute the existing reader command stream using the session resource owner.
use super::{abi, physical, FrameLease, PageGeometry, PageResources, PlaneBuffer};
#[cfg(feature = "reader-strips")]
use core::ffi::c_void;
use core::pin::Pin;
use xp_ui::reader::render::{self, Buffer, Command, Plane, Query, Renderer};

#[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
pub(in crate::app::epub) mod bands;
#[cfg(all(
    feature = "display-uc8253",
    not(feature = "reader-strips"),
    not(feature = "app-test")
))]
pub(in crate::app::epub) use bands::source_lost;
#[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
pub(in crate::app::epub) use bands::{FrozenPage, SharedBody};

#[cfg(feature = "display-uc8253")]
#[derive(Clone, Copy)]
pub(crate) enum Refusal {
    Images,
    ImageAllocation,
    Scratch,
    StatusTarget,
    StatusPaint,
    FontWriter,
    Generation,
    Heap,
    PlanAllocation,
    PlanCapacity,
    UnsupportedPlan,
    FirstBand,
    Install,
}
#[cfg(feature = "display-uc8253")]
impl Refusal {
    #[inline(never)]
    pub(crate) fn log(self, context: &impl Context) {
        if !context.log_enabled(0) {
            return;
        }
        context.log(
            0,
            match self {
                Self::ImageAllocation => b"Band refusal: image-allocation",
                Self::Images => b"Band refusal: images",
                Self::Scratch => b"Band refusal: scratch-allocation",
                Self::StatusTarget => b"Band refusal: status-target",
                Self::StatusPaint => b"Band refusal: status-paint",
                Self::FontWriter => b"Band refusal: font-writer",
                Self::Generation => b"Band refusal: font-generation",
                Self::Heap => b"Band refusal: heap-reserve",
                Self::PlanAllocation => b"Band refusal: plan-allocation",
                Self::PlanCapacity => b"Band refusal: plan-capacity",
                Self::UnsupportedPlan => b"Band refusal: unsupported-plan",
                Self::FirstBand => b"Band refusal: first-band",
                Self::Install => b"Band refusal: source-install",
            },
        );
    }
}

pub(crate) trait Context {
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    type BandStatus;
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    fn painted_peer(&self, _: &Self::BandStatus) -> Option<[u8; 32]> {
        None
    }
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    fn freeze_highlights(&self) -> Option<super::Highlights> {
        Some(Default::default())
    }

    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    fn freeze_status(&self) -> Option<Self::BandStatus>;
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    fn prepare_status(
        &self,
        status: &mut Self::BandStatus,
        target: &mut crate::page_render::direct::Target,
    ) -> bool;
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    fn sample(&self, status: &mut Self::BandStatus);
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    fn paint_sample(
        &self,
        status: &Self::BandStatus,
        target: &mut crate::page_render::direct::Target,
    );

    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    fn prewarm_status(&self, target: &mut crate::page_render::direct::Target);
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    fn font_identity(&self) -> Option<u32>;
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    fn remember_status(
        &self,
        _: &Self::BandStatus,
        _: u8,
        _: u32,
        _: u32,
        _: Option<super::ImageReceipt>,
    ) {
    }
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    fn release_optional_caches(&self) {}
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    fn remember_transient(&self) {}
    fn now(&self) -> u32;
    fn has_images(&self) -> bool;
    #[cfg(feature = "display-uc8253")]
    fn text_only(&self) -> bool {
        !self.has_images()
    }
    fn images_need_decode(&self) -> bool;
    fn elements(&self) -> u16;
    fn take_forced(&self) -> bool;
    fn counter(&self) -> u32;
    fn set_counter(&self, value: u32);
    fn frequency(&self) -> u32;
    fn text_aa(&self) -> bool;
    fn is_a4(&self) -> bool;
    fn image_reset(&self);
    fn paint(&self, owner: Pin<&PageResources>, mode: u8);
    #[cfg(feature = "paired-gray")]
    fn paint_pair(&self, _bytes: &mut [u8]) -> bool {
        false
    }
    fn highlights(&self);
    fn status(&self);
    const DEBUG_LOG: bool = true;
    fn log_enabled(&self, severity: u8) -> bool;
    fn log(&self, severity: u8, bytes: &[u8]);
}

// Separate from FrameLease: detach may re-enter this context during its Drop.
struct Replay<'a, P, C> {
    #[cfg_attr(not(feature = "reader-strips"), allow(dead_code))]
    owner: Pin<&'a PageResources>,
    physical: &'a P,
    context: &'a C,
}

struct Call<'a, P, C> {
    #[cfg(feature = "display-uc8253")]
    gray: core::cell::RefCell<Option<crate::page_render::gray::GrayPlan>>,
    frame: FrameLease<'a>,
    replay: &'a Replay<'a, P, C>,
    resources: &'static abi::Resources,
}

// Keep the reader and renderer in one stack frame during SD font error reporting.
#[inline(always)]
pub(crate) fn run<P: physical::Physical, C: Context>(
    owner: Pin<&PageResources>,
    arena: &[u8],
    physical: &P,
    context: &C,
    resources: &'static abi::Resources,
    geometry: PageGeometry,
    strips: bool,
) -> bool {
    let replay = core::pin::pin!(Replay {
        owner,
        physical,
        context
    });
    let frame = owner.begin_frame(arena, physical);
    frame.configure(geometry);
    let call = Call {
        #[cfg(feature = "display-uc8253")]
        gray: core::cell::RefCell::new(None),
        frame,
        replay: &replay,
        resources,
    };
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    if cfg!(feature = "band-only") || strips {
        render::prewarm(&call, || prewarm_status(&call));
        if let Ok(true) = bands::render(&call) {
            return true;
        }
        // The retry and any text-only presentation still borrow the prewarmed glyphs.
        call.frame.physical.release_images();
        return match bands::render(&call) {
            Ok(committed) => committed,
            Err(reason) => {
                reason.log(context);
                if !context.text_only()
                    && matches!(
                        reason,
                        Refusal::Images
                            | Refusal::ImageAllocation
                            | Refusal::Scratch
                            | Refusal::StatusTarget
                            | Refusal::StatusPaint
                            | Refusal::PlanAllocation
                    )
                {
                    return bands::without_images(&call).unwrap_or(false);
                }
                false
            }
        };
    }
    render::render(&call, strips);
    // The pinned callback context outlives the lease's final detach callback.
    drop(call);
    true
}

// Keep the temporary prewarm target out of both the ordinary and resident paint stacks.
#[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
#[inline(never)]
fn prewarm_status<P: physical::Physical, C: Context>(call: &Call<'_, P, C>) {
    if let Some(mut target) = unsafe { crate::page_render::gray::snapshot() } {
        target.glyphs.buffer = core::ptr::NonNull::<u8>::dangling().as_ptr();
        target.glyphs.buffer_len = 0;
        target.glyphs.rows = 0;
        call.replay.context.prewarm_status(&mut target);
    } else {
        call.replay.context.status();
    }
}

fn buffer(value: Buffer) -> PlaneBuffer {
    match value {
        Buffer::Lsb => PlaneBuffer::Lsb,
        Buffer::Msb => PlaneBuffer::Msb,
        Buffer::Scratch => PlaneBuffer::Scratch,
    }
}
fn plane(value: Plane) -> u8 {
    match value {
        Plane::Bw => 0,
        Plane::Lsb => 1,
        Plane::Msb => 2,
    }
}

#[cfg(feature = "reader-strips")]
unsafe extern "C" fn paint<P: physical::Physical, C: Context>(
    raw: *mut c_void,
    scratch: *mut u8,
    y: u16,
    rows: u16,
) -> u32 {
    let replay = unsafe { &*raw.cast::<Replay<'_, P, C>>() };
    unsafe {
        replay.owner.replay(
            replay.physical,
            scratch,
            y,
            rows,
            || replay.context.highlights(),
            || replay.context.paint(replay.owner, 0),
        )
    }
}

#[cfg(feature = "display-uc8253")]
impl<P: physical::Physical, C: Context> Call<'_, P, C> {
    #[inline(never)]
    fn prepare_gray(&self, frozen: bool, mixed: bool) -> Result<(), Refusal> {
        use crate::page_render::gray::{self, GrayPlan, PLAN_BYTES};
        // Buffered gray still needs a strip. A frozen plan already owns its scratch.
        let required = PLAN_BYTES as u32 + 7920;
        if !frozen
            && (self.replay.physical.query(physical::Query::FreeHeap) < required + 50 * 1024
                || self.replay.physical.query(physical::Query::MaxBlock) < required + 1024)
        {
            return Err(Refusal::Heap);
        }
        let Some(mut plan) = GrayPlan::new(self.resources) else {
            return Err(Refusal::PlanAllocation);
        };
        if frozen {
            if !mixed {
                plan.freeze_bitmaps();
            } else {
                plan.freeze_image_page();
            }
        }
        let page = self.frame.owner.frame.page();
        unsafe { gray::prepare(&mut plan, self.frame.arena, page.font, page.left, page.top) };
        if plan.retry_packed() {
            unsafe { gray::prepare(&mut plan, self.frame.arena, page.font, page.left, page.top) };
        }
        if !plan.valid() || plan.capacity_exceeded() || plan.partial() {
            let reason = if plan.capacity_exceeded() {
                Refusal::PlanCapacity
            } else {
                Refusal::UnsupportedPlan
            };
            if !plan.valid() {
                return Err(reason);
            }
            reason.log(self.replay.context);
        }
        self.gray.replace(Some(plan));
        Ok(())
    }
}

impl<P: physical::Physical, C: Context> Renderer for Call<'_, P, C> {
    #[cfg(feature = "paired-gray")]
    fn upload_gray_planes(&self, absolute: bool, text: bool) -> bool {
        let rows = self.query(Query::Height) as u16;
        let bytes = usize::from(rows) * self.query(Query::WidthBytes) as usize;
        if bytes == 0 || bytes > isize::MAX as usize / 2 {
            return false;
        }
        let Some(storage) = self.frame.owner.gray_storage.reserve(2 * bytes) else {
            return false;
        };
        let physical = self.replay.physical;
        let mut op = physical::Op::new(physical::Kind::StripBegin);
        op.rows = rows;
        // The active frame lease serializes use of the two adjacent planes.
        let data = storage.as_ptr();
        self.execute(Command::Mode(Plane::Lsb));
        let paired = !absolute
            && text
            && self.replay.context.paint_pair(unsafe {
                data.write_bytes(0, 2 * bytes);
                core::slice::from_raw_parts_mut(data, 2 * bytes)
            });
        if !paired || self.replay.context.is_a4() {
            for i in 0..2 {
                if i == 1 {
                    self.execute(Command::Mode(Plane::Msb));
                }
                op.buffer = unsafe { data.add(i * bytes) };
                physical.operation(&op);
                if !paired {
                    self.execute(Command::Clear(if absolute { 255 } else { 0 }));
                    if self.replay.context.is_a4() {
                        self.execute(Command::Highlights);
                    }
                    self.execute(if absolute || text {
                        Command::Page
                    } else {
                        Command::Images
                    });
                }
                if absolute || self.replay.context.is_a4() {
                    self.execute(Command::Status);
                }
                self.execute(Command::StripEnd);
            }
        }
        self.execute(Command::Wait);
        op.kind = physical::Kind::WritePlane as u8;
        for i in 0..2 {
            op.mode = 1 + i as u8;
            op.buffer = unsafe { data.add(i * bytes) };
            physical.operation(&op);
        }
        true
    }

    fn query(&self, query: Query) -> u32 {
        let context = self.replay.context;
        let physical = match query {
            Query::Now => return context.now(),
            Query::HasImages => {
                let frame = &self.frame.owner.frame;
                let images = context.has_images();
                frame.set_page(PageGeometry {
                    images,
                    ..frame.page()
                });
                return u32::from(images);
            }
            Query::ImagesNeedDecode => {
                #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
                if self.frame.owner.frame.page().placeholder_sent {
                    return 0;
                }
                return u32::from(context.images_need_decode());
            }
            Query::TakeForced => return u32::from(context.take_forced()),
            Query::Counter => return context.counter(),
            Query::Frequency => return context.frequency(),
            Query::TextAa => return u32::from(context.text_aa()),
            Query::IsA4 => return u32::from(context.is_a4()),
            Query::Elements => return u32::from(context.elements()),
            Query::IsBw => physical::Query::IsBw,
            Query::IsX3 => physical::Query::IsX3,
            Query::IsUc8279 => physical::Query::IsUc8279,
            Query::AbsoluteSupported => physical::Query::AbsoluteSupported,
            Query::OverlayCaps => physical::Query::OverlayCaps,
            Query::AbsoluteCaps => physical::Query::AbsoluteCaps,
            Query::StripBoard => physical::Query::StripBoard,
            Query::WidthBytes => physical::Query::WidthBytes,
            Query::Height => physical::Query::Height,
            Query::FreeHeap => physical::Query::FreeHeap,
            Query::MaxBlock => physical::Query::MaxBlock,
        };
        self.replay.physical.query(physical)
    }

    fn execute(&self, command: Command) -> u32 {
        let physical = self.replay.physical;
        let context = self.replay.context;
        let mut op = physical::Op::new(physical::Kind::Clear);
        op.kind = match command {
            Command::ImageReset => {
                context.image_reset();
                return 0;
            }
            Command::PrewarmBegin => {
                self.frame.begin_prewarm(self.resources.font_owner);
                return 0;
            }
            Command::PrewarmEnd => {
                self.frame.finish_scan();
                return 0;
            }
            Command::Page => {
                #[cfg(feature = "display-uc8253")]
                {
                    let mut current = self.gray.borrow_mut();
                    if let Some(plan) = current.as_mut() {
                        if unsafe { plan.replay() } {
                            return 0;
                        }
                        current.take();
                    }
                }
                context.paint(self.frame.owner, 0);
                return 0;
            }
            Command::Images => {
                context.paint(self.frame.owner, 1);
                return 0;
            }
            Command::Placeholders => {
                context.paint(self.frame.owner, 2);
                return 0;
            }
            Command::Highlights => {
                context.highlights();
                return 0;
            }
            Command::Status => {
                context.status();
                return 0;
            }
            Command::SetCounter(value) => {
                context.set_counter(value);
                return 0;
            }
            #[cfg(feature = "band-only")]
            Command::Allocate { .. } => return 0,
            #[cfg(not(feature = "band-only"))]
            Command::Allocate { buffer: id, bytes } => {
                if self
                    .frame
                    .allocate(self.resources, buffer(id), bytes as usize)
                {
                    return 1;
                }
                #[cfg(feature = "display-uc8253")]
                if matches!(id, Buffer::Scratch) && self.gray.take().is_some() {
                    return u32::from(self.frame.allocate(
                        self.resources,
                        buffer(id),
                        bytes as usize,
                    ));
                }
                return 0;
            }
            Command::BorrowScratch => {
                #[cfg(feature = "reader-strips")]
                return u32::from(self.frame.borrow_scratch());
                #[cfg(not(feature = "reader-strips"))]
                return 0;
            }
            Command::PrepareStrips { images } => {
                #[cfg(feature = "reader-strips")]
                return u32::from(self.frame.owner.prepare_strips(
                    self.resources,
                    physical.query(physical::Query::WidthBytes) as usize,
                    images,
                ));
                #[cfg(not(feature = "reader-strips"))]
                {
                    let _ = images;
                    return 0;
                }
            }
            Command::ImageWindow => {
                #[cfg(feature = "reader-strips")]
                {
                    let bytes = self.frame.owner.strips.image_window.pointer();
                    physical.image_window(bytes, if bytes.is_null() { 0 } else { 4096 });
                    self.frame.window_installed();
                }
                return 0;
            }
            Command::RecordBegin => {
                #[cfg(feature = "reader-strips")]
                self.frame.record_begin();
                return 0;
            }
            Command::RecordEnd => {
                #[cfg(feature = "reader-strips")]
                return u32::from(self.frame.record_end());
                #[cfg(not(feature = "reader-strips"))]
                return 0;
            }
            Command::SetSource { scratch_bytes } => {
                #[cfg(feature = "reader-strips")]
                {
                    let owner = self.frame.owner;
                    let source = owner
                        .frame
                        .strips
                        .source
                        .get()
                        .cast::<crate::display_source::DisplaySource>();
                    unsafe {
                        source.write(crate::display_source::DisplaySource {
                            struct_size: core::mem::size_of::<crate::display_source::DisplaySource>(
                            ) as u32,
                            ctx: (self.replay as *const Replay<'_, P, C>).cast_mut().cast(),
                            scratch: owner.strips.scratch.pointer(),
                            capacity: scratch_bytes,
                            rows: 80,
                            width: physical.query(physical::Query::Width) as u16,
                            paint: Some(paint::<P, C>),
                        });
                    }
                    let installed = physical.source(source);
                    self.frame.source_installed(installed);
                    return u32::from(installed);
                }
                #[cfg(not(feature = "reader-strips"))]
                {
                    let _ = scratch_bytes;
                    return 0;
                }
            }
            Command::ClearPlan => {
                #[cfg(feature = "reader-strips")]
                self.frame.clear_plan();
                return 0;
            }
            Command::ClearWindow => {
                #[cfg(feature = "reader-strips")]
                {
                    physical.clear_window();
                    self.frame.owner.strips.window_loan.set(false);
                }
                return 0;
            }
            Command::ReleaseStrips => {
                #[cfg(feature = "reader-strips")]
                self.frame.owner.release_idle_strips();
                return 0;
            }
            Command::Mark(index) => {
                let frame = &self.frame.owner.frame;
                let mut value = frame.times();
                value[index as usize] = context.now();
                frame.usage.set(super::FrameUse::Drawing {
                    times: value,
                    page: frame.page(),
                });
                return 0;
            }
            Command::Log(message) => {
                super::logging::log(
                    context,
                    message,
                    self.frame.owner.frame.times(),
                    self.frame.owner.frame.page().images,
                    !self.frame.buffer(PlaneBuffer::Msb).is_null(),
                    physical.query(physical::Query::WidthBytes),
                );
                return 0;
            }
            Command::Clear(value) => {
                op.value = u32::from(value);
                physical::Kind::Clear
            }
            Command::Display(mode) => {
                op.mode = mode as u8;
                physical::Kind::Display
            }
            Command::DisplayAsync(mode) => {
                op.mode = mode as u8;
                physical::Kind::DisplayAsync
            }
            Command::GrayBase(mode) => {
                op.mode = mode as u8;
                #[cfg(feature = "display-uc8253")]
                if !cfg!(feature = "reader-strips")
                    && physical.query(physical::Query::UsesBandPath) != 0
                    && context.text_aa()
                    && !self.frame.owner.frame.page().inverted
                    && context.text_only()
                {
                    op.kind = physical::Kind::GrayBase as u8;
                    let result = physical.operation(&op);
                    let _ = self.prepare_gray(false, false);
                    return result;
                }
                physical::Kind::GrayBase
            }
            Command::AbsoluteBase(mode) => {
                op.mode = mode as u8;
                physical::Kind::AbsoluteBase
            }
            Command::Precondition => physical::Kind::Precondition,
            Command::Mode(mode) => {
                op.mode = plane(mode);
                physical::Kind::Mode
            }
            Command::StripBegin {
                buffer: id,
                y,
                rows,
                offset,
            } => {
                op.buffer = unsafe { self.frame.buffer(buffer(id)).add(offset as usize) };
                op.y = y;
                op.rows = rows;
                physical::Kind::StripBegin
            }
            Command::StripEnd => physical::Kind::StripEnd,
            Command::Wait => physical::Kind::Wait,
            Command::WritePlane {
                buffer: id,
                plane: mode,
                y,
                rows,
            } => {
                op.buffer = self.frame.buffer(buffer(id));
                op.mode = plane(mode);
                op.y = y;
                op.rows = rows;
                physical::Kind::WritePlane
            }
            Command::GrayDisplay => physical::Kind::GrayDisplay,
            Command::Cleanup => physical::Kind::Cleanup,
            Command::StoreBw => physical::Kind::StoreBw,
            Command::RestoreBw => physical::Kind::RestoreBw,
            Command::CopyLsb => physical::Kind::CopyLsb,
            Command::CopyMsb => physical::Kind::CopyMsb,
        } as u8;
        physical.operation(&op)
    }
}
