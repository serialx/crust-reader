extern crate alloc;
use super::{
    app_abi,
    page::Page,
    page_view::View,
    render_resources::{
        physical::{Physical, Query as PhysicalQuery},
        renderer::{self, Context},
        PageGeometry,
    },
    EpubSession, ResourceAccess,
};

#[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
pub(super) struct BandStatus {
    pub(super) facts: xp_ui::reader::status::Facts,
    paint: Option<super::status_paint::prepared::Prepared>,
    operands: StatusOperands,
    peer: core::cell::Cell<[u8; 32]>,
    publication: super::view_values::StatusPublication,
    pub(super) highlights: super::render_resources::Highlights,
}
#[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
struct StatusOperands {
    value: Option<super::abi::XpEpubStatus>,
    title: xp_ui::network::wifi_resources::SmallZ,
}
#[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
impl BandStatus {
    #[inline(never)]
    fn sample(
        owner: &EpubSession,
        access: &ResourceAccess<'_>,
        chapter_spine: Option<i32>,
        title_source: super::view_values::StatusTitle<'_>,
    ) -> Option<alloc::boxed::Box<Self>> {
        let mut status = unsafe {
            crate::app::stable_owner::allocate(|p: *mut BandStatus| {
                p.write(BandStatus {
                    facts: Default::default(),
                    highlights: Default::default(),
                    paint: None,
                    peer: core::cell::Cell::new([0; 32]),
                    publication: Default::default(),
                    operands: StatusOperands {
                        value: None,
                        title: xp_ui::network::wifi_resources::SmallZ::new(),
                    },
                })
            })
        }?;
        let BandStatus {
            facts,
            publication,
            operands,
            peer,
            ..
        } = &mut *status;
        let mut copied = true;
        let title_source = match title_source {
            super::view_values::StatusTitle::Live => super::view_values::StatusTitle::Capture(peer),
            saved => saved,
        };
        let ready = owner.sample_status(
            access,
            true,
            chapter_spine,
            title_source,
            |f, p| {
                *facts = *f;
                *publication = p;
            },
            &mut |_, v| {
                let bytes = unsafe { v.title.bytes() }.unwrap_or_default();
                copied = operands
                    .title
                    .try_reserve(bytes.len())
                    .and_then(|_| operands.title.write_joined(&[bytes]))
                    .is_ok();
                operands.value = Some(super::abi::XpEpubStatus {
                    title: app_abi::Text::from_bytes(&[]),
                    ..*v
                });
            },
        );
        (ready && copied).then_some(status)
    }

    pub(super) unsafe fn painter(
        &self,
        target: &mut crate::page_render::direct::Target,
        out: &mut Option<super::status_paint::prepared::Prepared>,
    ) -> bool {
        let Some(mut value) = self.operands.value else {
            return true;
        };
        value.title = app_abi::Text::from_bytes(self.operands.title.as_bytes());
        super::status_paint::prepared::Prepared::fill(out, &self.facts, &value, target)
    }
}
struct RenderContext<'a, 'b> {
    access: &'a ResourceAccess<'b>,
    page: View<'a>,
    dither_images: bool,
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    recovery: Option<&'a super::render_resources::PageReceipt>,
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    receipt: core::cell::Cell<Option<super::render_resources::PageReceipt>>,
}
impl RenderContext<'_, '_> {
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    #[inline(never)]
    fn resident_page(&self) -> bool {
        self.access.owner.leaves.query(PhysicalQuery::UsesBandPath) != 0
    }
    fn geometry(&self) -> PageGeometry {
        self.access.owner.page_resources(self.access).geometry()
    }
}
impl Context for RenderContext<'_, '_> {
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    fn painted_peer(&self, status: &Self::BandStatus) -> Option<[u8; 32]> {
        (self.recovery.is_none() && self.receipt.get().is_some()).then(|| status.peer.get())
    }
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    fn release_optional_caches(&self) {
        let owner = self.access.owner;
        unsafe {
            owner.leaves.font_release(owner.resources.font_owner);
            crate::assets::xp_assets_image_reset(true);
        }
    }
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    fn remember_transient(&self) {
        #[cfg(not(feature = "app-test"))]
        self.access.owner.remember_before_popup(self.access);
    }
    fn now(&self) -> u32 {
        unsafe { (self.access.owner.runtime.now_ms)() }
    }
    fn has_images(&self) -> bool {
        !self.dither_images && self.page.has_images()
    }
    #[cfg(feature = "display-uc8253")]
    fn text_only(&self) -> bool {
        !self.page.has_images()
    }
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    #[inline(never)]
    fn prewarm_status(&self, target: &mut crate::page_render::direct::Target) {
        self.access
            .owner
            .with_status(self.access, &mut |facts, value| unsafe {
                super::status_paint::paint_target(facts, value, target, true);
            });
    }
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    type BandStatus = alloc::boxed::Box<BandStatus>;
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    fn freeze_highlights(&self) -> Option<super::render_resources::Highlights> {
        let geometry = self.geometry();
        self.access.owner.prepare_highlights(
            self.access,
            self.page,
            geometry.font,
            geometry.top,
            geometry.left,
            self.recovery.is_some(),
        )
    }
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    #[inline(never)]
    fn freeze_status(&self) -> Option<Self::BandStatus> {
        if let Some(saved) = self.recovery {
            return self.access.owner.previous_status(self.access, saved);
        }
        BandStatus::sample(
            self.access.owner,
            self.access,
            None,
            super::view_values::StatusTitle::Live,
        )
    }
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    #[inline(never)]
    fn prepare_status(
        &self,
        status: &mut Self::BandStatus,
        target: &mut crate::page_render::direct::Target,
    ) -> bool {
        if let Some(mut value) = status.operands.value {
            let title = core::mem::replace(
                &mut status.operands.title,
                xp_ui::network::wifi_resources::SmallZ::new(),
            );
            value.title = app_abi::Text::from_bytes(title.as_bytes());
            status.paint = unsafe {
                super::status_paint::prepared::Prepared::new(&status.facts, &value, target)
            };
            return status.paint.is_some();
        }
        true
    }
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    #[inline(never)]
    fn sample(&self, status: &mut Self::BandStatus) {
        if self.recovery.is_some() {
            return;
        }
        #[cfg(not(feature = "app-test"))]
        unsafe {
            (self.access.owner.leaves.status_facts)(
                &mut status.facts,
                super::abi::StatusPhase::Commit,
            )
        };
        let p = status.publication;
        self.access
            .owner
            .publish_status(p.progress, p.shown, p.note);
    }
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    fn paint_sample(
        &self,
        status: &Self::BandStatus,
        target: &mut crate::page_render::direct::Target,
    ) {
        if let Some(paint) = &status.paint {
            unsafe { paint.paint(&status.facts, &target.glyphs) };
        }
    }
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    fn font_identity(&self) -> Option<u32> {
        let owner = self.access.owner;
        unsafe {
            super::render_resources::font_identity(
                owner.leaves,
                owner.resources,
                self.page.arena(),
                self.geometry().font,
            )
        }
    }
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    fn remember_status(
        &self,
        status: &Self::BandStatus,
        orientation: u8,
        font_identity: u32,
        status_crc: u32,
        images: Option<super::render_resources::ImageReceipt>,
    ) {
        use super::render_resources::{PageReceipt, StatusCounters, StatusReading};
        let g = self.geometry();
        let (Ok(left), Ok(top), Ok(status_top)) =
            (g.left.try_into(), g.top.try_into(), g.status_top.try_into())
        else {
            return;
        };
        let counters = match status.operands.value {
            Some(v) => {
                let (Ok(page), Ok(pages), Ok(y_offset)) =
                    (v.page.try_into(), v.pages.try_into(), v.y_offset.try_into())
                else {
                    return;
                };
                Some(StatusCounters {
                    page,
                    pages,
                    y_offset,
                    book_progress: v.book_progress,
                    building: v.building != 0,
                    bookmarked: v.bookmarked,
                })
            }
            None => None,
        };
        self.receipt.set(Some(PageReceipt {
            messages: [core::ptr::null(); 2],
            progress: [u8::MAX; 2],
            images,
            counters,
            sample: StatusReading {
                auto_rate: status.publication.rate,
                clock: status.facts.clock,
                charging: status.facts.charging,
                battery: status.facts.battery_percent,
                clock_valid: status.facts.clock_valid,
            },
            source_crc: xp_core::crc32(self.page.arena()),
            status_crc,
            font_identity,
            display: super::render_resources::PageDisplay::new(
                orientation,
                self.text_aa(),
                self.counter().cast_signed() <= 1,
                status.publication.note,
            ),
            font: g.font,
            left,
            top,
            status_top,
        }));
    }
    fn images_need_decode(&self) -> bool {
        #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
        if self.recovery.is_some() {
            return false;
        }
        self.page.info(self.access.owner.leaves).images_need_decode != 0
    }
    fn elements(&self) -> u16 {
        self.page.element_count()
    }
    fn take_forced(&self) -> bool {
        #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
        if self.recovery.is_some() {
            return false;
        }
        self.access.owner.take_forced_refresh(self.access)
    }
    fn counter(&self) -> u32 {
        #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
        if let Some(saved) = self.recovery {
            return if saved.display.clean_base() { 1 } else { 2 };
        }
        self.access.owner.render_refresh_counter(self.access) as u32
    }
    fn set_counter(&self, value: u32) {
        #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
        if self.recovery.is_some() {
            return;
        }
        self.access
            .owner
            .set_render_refresh_counter(self.access, value.cast_signed());
    }
    fn frequency(&self) -> u32 {
        self.access.owner.refresh_frequency(self.access) as u32
    }
    fn text_aa(&self) -> bool {
        #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
        if let Some(saved) = self.recovery {
            return saved.display.text_aa();
        }
        self.access.owner.settings(false).text_aa != 0
    }
    fn is_a4(&self) -> bool {
        self.access.owner.overlay_geometry().a4 != 0
    }
    fn image_reset(&self) {
        unsafe { crate::assets::xp_assets_image_reset(false) };
    }
    fn paint(&self, owner: core::pin::Pin<&super::render_resources::PageResources>, mode: u8) {
        #[cfg(not(feature = "reader-strips"))]
        let _ = owner;
        let geometry = self.geometry();
        #[allow(unused_mut)]
        let mut request = crate::page_render::direct::Request {
            font: geometry.font,
            x: geometry.left,
            y: geometry.top,
            mode,
            plan: core::ptr::null_mut(),
            bounds: core::ptr::null_mut(),
            count: 0,
            prepare: 0,
            dither_images: u8::from(self.dither_images),
        };
        #[cfg(feature = "reader-strips")]
        if let Some((plan, bounds, preparing)) = owner.plan_loan() {
            request.plan = plan;
            request.bounds = bounds.cast();
            request.count = usize::from(self.page.element_count());
            request.prepare = u8::from(preparing);
        }
        let status = unsafe {
            crate::page_render::direct::paint_request_current(self.page.arena(), &request)
        };
        log_page_status(self.access.owner.leaves, status);
    }
    #[cfg(feature = "paired-gray")]
    fn paint_pair(&self, bytes: &mut [u8]) -> bool {
        if self.page.has_images() || self.is_a4() && self.access.owner.has_clippings() {
            return false;
        }
        let geometry = self.geometry();
        let request = crate::page_render::direct::Request {
            font: geometry.font,
            x: geometry.left,
            y: geometry.top,
            mode: 0,
            plan: core::ptr::null_mut(),
            bounds: core::ptr::null_mut(),
            count: 0,
            prepare: 0,
            dither_images: 0,
        };
        unsafe { crate::page_render::direct::paint_pair(self.page.arena(), &request, bytes) }
    }
    fn highlights(&self) {
        let geometry = self.geometry();
        self.access.owner.draw_clipping_highlights(
            self.access,
            self.page,
            geometry.font,
            geometry.top,
            geometry.left,
        );
    }
    fn status(&self) {
        self.access.owner.render_status_bar(self.access);
    }
    fn log_enabled(&self, severity: u8) -> bool {
        unsafe { (self.access.owner.leaves.log_enabled)(severity) != 0 }
    }
    fn log(&self, severity: u8, bytes: &[u8]) {
        unsafe {
            (self.access.owner.leaves.log)(
                severity,
                app_abi::Text {
                    data: b"ERS".as_ptr(),
                    len: 3,
                },
                app_abi::Text {
                    data: bytes.as_ptr(),
                    len: bytes.len(),
                },
            )
        };
    }
}

pub(super) fn log_page_status(leaves: &super::abi::XpEpubLeaves, status: u32) {
    let message: &[u8] = match status {
        1 => b"Invalid page render (1)",
        2 => b"Invalid page render (2)",
        _ => return,
    };
    unsafe {
        (leaves.log)(
            1,
            app_abi::Text::from_bytes(b"GFX"),
            app_abi::Text::from_bytes(message),
        );
    }
}
impl EpubSession {
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    #[inline(never)]
    pub(super) unsafe fn freeze_page(
        &self,
        access: &ResourceAccess<'_>,
        lost_partial: &mut bool,
    ) -> Option<alloc::boxed::Box<renderer::FrozenPage>> {
        // Borrow the copied receipt. A second copy would lie under the page scan.
        let receipt = self.page_resources(access).receipt();
        let receipt = receipt.as_ref()?;
        let page = self.committed_page(access, lost_partial)?;
        self.freeze_loaded_page(
            access,
            &page,
            receipt,
            self.page_resources(access).overlay_backing(),
        )
    }

    #[cfg(all(
        feature = "display-uc8253",
        not(feature = "reader-strips"),
        not(feature = "app-test")
    ))]
    fn committed_location(
        &self,
    ) -> (
        super::state::Position,
        Option<super::section_owner::PageRange>,
    ) {
        self.with_recovery(|s, r| (r.committed_position.unwrap_or(s.current), r.committed_range))
            .unwrap_or_else(|| self.model(|s| (s.current, None)))
    }

    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    unsafe fn committed_page(
        &self,
        access: &ResourceAccess<'_>,
        _lost_partial: &mut bool,
    ) -> Option<Page> {
        #[cfg(not(feature = "app-test"))]
        let (pos, range) = self.committed_location();
        #[cfg(not(feature = "app-test"))]
        let page = if let Some(section) = self
            .section(access)
            .filter(|s| s.as_ref().spine == pos.spine)
        {
            self.load_page(section, pos.page)?
        } else {
            super::section_owner::CachedSection::open(
                self.book(access)?,
                pos.spine,
                self.resources,
                self.leaves,
            )?
            .committed_page(pos.page.try_into().ok()?, range, _lost_partial)?
        };
        #[cfg(feature = "app-test")]
        let page = self.load_page(self.section(access)?, self.model(|s| s.current.page))?;
        Some(page)
    }

    #[cfg(all(
        feature = "display-uc8253",
        not(feature = "reader-strips"),
        target_os = "none",
        not(feature = "app-test")
    ))]
    #[inline(never)]
    pub(super) unsafe fn repaint_committed(
        &self,
        access: &ResourceAccess<'_>,
        saved: super::render_resources::PageReceipt,
    ) -> bool {
        let Some(page) = self.committed_page(access, &mut false) else {
            return false;
        };
        let view = page.borrow();
        if !saved.matches(self.leaves, self.resources, view.arena()) {
            return false;
        }
        let context = RenderContext {
            access,
            page: view,
            dither_images: saved.images.is_some_and(|i| i.dither),
            recovery: Some(&saved),
            receipt: core::cell::Cell::new(None),
        };
        let geometry = PageGeometry {
            font: saved.font,
            left: saved.left.into(),
            top: saved.top.into(),
            status_top: saved.status_top.into(),
            inverted: self.leaves.query(PhysicalQuery::Inverted) != 0,
            placeholder_sent: true,
            ..PageGeometry::EMPTY
        };
        if !renderer::run(
            self.page_resources(access),
            view.arena(),
            self.leaves,
            &context,
            self.resources,
            geometry,
            true,
        ) {
            return false;
        }
        self.page_resources(access).remember(saved);
        pages::publish(self)
    }

    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    pub(super) unsafe fn freeze_loaded_page(
        &self,
        access: &ResourceAccess<'_>,
        page: &Page,
        receipt: &super::render_resources::PageReceipt,
        overlay: bool,
    ) -> Option<alloc::boxed::Box<renderer::FrozenPage>> {
        let view = page.borrow();
        if view.has_images() != receipt.images.is_some() {
            return None;
        }
        let _scan = receipt.scan(self.leaves, self.resources, view.arena())?;
        let mut sample = self.previous_status(access, receipt)?;
        sample.highlights = self.prepare_highlights(
            access,
            view,
            receipt.font,
            receipt.top.into(),
            receipt.left.into(),
            true,
        )?;
        renderer::FrozenPage::prepare(self.resources, view.arena(), receipt, &sample, overlay)
    }

    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    fn previous_status(
        &self,
        access: &ResourceAccess<'_>,
        receipt: &super::render_resources::PageReceipt,
    ) -> Option<alloc::boxed::Box<BandStatus>> {
        #[cfg(not(feature = "app-test"))]
        let chapter_spine = Some(self.committed_location().0.spine);
        #[cfg(feature = "app-test")]
        let chapter_spine = None;
        #[cfg(all(target_os = "none", not(feature = "app-test")))]
        let peer = unsafe { &*crate::page_render::images::resident::history::committed_peer()? };
        #[cfg(any(not(target_os = "none"), feature = "app-test"))]
        let peer = &[0; 32];
        let title = super::view_values::StatusTitle::Committed {
            rate: receipt.sample.auto_rate,
            note: receipt.display.link_note(),
            peer,
        };
        let mut sample = BandStatus::sample(self, access, chapter_spine, title)?;
        match (sample.operands.value.as_mut(), receipt.counters) {
            (Some(value), Some(saved)) => {
                value.page = saved.page.into();
                value.pages = saved.pages.into();
                value.book_progress = saved.book_progress;
                value.y_offset = saved.y_offset.into();
                value.building = u8::from(saved.building);
                value.bookmarked = saved.bookmarked;
            }
            (_, None) => sample.operands.value = None,
            (None, Some(_)) => return None,
        }
        sample.facts.clock = receipt.sample.clock;
        sample.facts.clock_valid = receipt.sample.clock_valid;
        sample.facts.battery_percent = receipt.sample.battery;
        sample.facts.charging = receipt.sample.charging;
        Some(sample)
    }

    #[inline(never)]
    fn reader_refresh(&self, enabled: bool) {
        use super::render_resources::physical::{Kind, Op};
        let mut op = Op::new(Kind::ReaderRefresh);
        op.value = u32::from(enabled);
        self.leaves.operation(&op);
    }

    // The page context and its receipt are not under the popups of the book render.
    #[inline(never)]
    pub(super) fn render_contents(
        &self,
        access: &ResourceAccess<'_>,
        page: Page,
        font: i32,
        dither_images: bool,
        margins: [i32; 4],
        strip_enabled: bool,
    ) -> bool {
        #[cfg(feature = "app-test")]
        if matches!(page.borrow(), View::Legacy(..)) {
            self.render_legacy_contents(access, page, font, margins, strip_enabled);
            return true;
        }
        #[cfg(feature = "app-test")]
        assert!(self.legacy_pages.get().is_none() && self.render_hooks.is_none());
        let view = page.borrow();
        let context = RenderContext {
            access,
            page: view,
            dither_images,
            #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
            recovery: None,
            #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
            receipt: core::cell::Cell::new(None),
        };
        let geometry = PageGeometry {
            font,
            left: margins[3],
            top: margins[0],
            status_top: self.overlay_geometry().height - margins[2] - 8,
            inverted: self.leaves.query(PhysicalQuery::Inverted) != 0,
            ..PageGeometry::EMPTY
        };
        #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
        let strip_enabled = {
            let _ = strip_enabled;
            context.resident_page()
        };
        #[cfg(all(
            feature = "display-uc8253",
            not(feature = "reader-strips"),
            target_os = "none",
            not(feature = "app-test")
        ))]
        if strip_enabled {
            if !unsafe { pages::ensure(self) } {
                context.release_optional_caches();
                if !unsafe { pages::ensure(self) } {
                    return false;
                }
            }
        }
        #[cfg(any(feature = "display-uc8279c-a4", feature = "display-ssd2677"))]
        let full_tone = |enabled: bool| {
            use super::render_resources::physical::{Kind, Op};
            let mut op = Op::new(Kind::FullTone);
            op.value = u32::from(enabled);
            self.leaves.operation(&op);
        };
        #[cfg(any(feature = "display-uc8279c-a4", feature = "display-ssd2677"))]
        full_tone(context.has_images());
        self.reader_refresh(true);
        let committed = renderer::run(
            self.page_resources(access),
            view.arena(),
            self.leaves,
            &context,
            self.resources,
            geometry,
            strip_enabled,
        );
        #[cfg(any(feature = "display-uc8279c-a4", feature = "display-ssd2677"))]
        full_tone(false);
        self.reader_refresh(false);
        #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
        if committed {
            self.publish_receipt(access, &context.receipt);
        }
        // The run's frame lease detaches all Page/source loans before Page release.
        drop(page);
        committed
    }

    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    #[inline(never)]
    fn publish_receipt(
        &self,
        access: &ResourceAccess<'_>,
        receipt: &core::cell::Cell<Option<super::render_resources::PageReceipt>>,
    ) {
        if let Some(receipt) = receipt.get() {
            if receipt.images.is_none() {
                use crate::page_render::images::resident::history;
                history::publish(0, history::Fingerprints::Empty);
            }
            self.page_resources(access).remember(receipt);
            #[cfg(all(target_os = "none", not(feature = "app-test")))]
            unsafe {
                pages::publish(self);
            }
        }
    }
}

#[cfg(feature = "app-test")]
use core::ffi::c_void;
#[cfg(feature = "app-test")]
use xp_ui::reader::render::{self, Command, PhysicalRenderer, Query, Renderer};

#[cfg(feature = "app-test")]
struct RenderCall<'a, 'b> {
    access: &'a ResourceAccess<'b>,
    native: PhysicalRenderer<'a>,
    page: View<'a>,
    font: i32,
    left: i32,
    top: i32,
}
#[cfg(feature = "app-test")]
impl RenderCall<'_, '_> {
    fn highlights(&self, page: View<'_>, font: i32, left: i32, top: i32) {
        let owner = self.access.owner;
        #[cfg(feature = "app-test")]
        if let Some(hook) = owner.render_hooks {
            unsafe { (hook.highlights)(hook.context, page.fixture_pointer(), font, top, left) };
            return;
        }
        owner.draw_clipping_highlights(self.access, page, font, top, left);
    }
}
#[cfg(feature = "app-test")]
impl Drop for RenderCall<'_, '_> {
    fn drop(&mut self) {
        let owner = self.access.owner;
        unsafe { (owner.legacy_render().render_finish_page)(owner.native(self.access)) };
    }
}

#[cfg(feature = "app-test")]
impl Renderer for RenderCall<'_, '_> {
    fn query(&self, query: Query) -> u32 {
        let owner = self.access.owner;
        match query {
            Query::TakeForced => u32::from(owner.take_forced_refresh(self.access)),
            Query::Counter => owner.render_refresh_counter(self.access) as u32,
            _ => self.native.query(query),
        }
    }
    fn execute(&self, command: Command) -> u32 {
        let owner = self.access.owner;
        match command {
            Command::Status => {
                #[cfg(feature = "app-test")]
                if let Some(hook) = owner.render_hooks {
                    unsafe { (hook.status)(hook.context) };
                    return 0;
                }
                owner.render_status_bar(self.access);
            }
            Command::Highlights => {
                self.highlights(self.page, self.font, self.left, self.top);
            }
            Command::SetCounter(value) => {
                owner.set_render_refresh_counter(self.access, value as i32);
            }
            _ => return self.native.execute(command),
        }
        0
    }
}
#[cfg(feature = "app-test")]
impl EpubSession {
    pub(super) fn render_legacy_contents(
        &self,
        access: &ResourceAccess<'_>,
        page: Page,
        font: i32,
        margins: [i32; 4],
        strip_enabled: bool,
    ) {
        let native = self.native(access);
        let services = unsafe { (self.legacy_render().render_services)(native).as_ref() }
            .expect("physical renderer services");
        let call = RenderCall {
            access,
            native: unsafe { PhysicalRenderer::new(services) },
            page: page.borrow(),
            font,
            left: margins[3],
            top: margins[0],
        };
        let context = (&call as *const RenderCall<'_, '_>).cast_mut().cast();
        let View::Legacy(raw, services) = page.borrow() else {
            panic!("legacy Page required");
        };
        unsafe {
            (services.render_bind_page)(
                native,
                raw.as_ptr(),
                font,
                margins[3],
                margins[0],
                margins[2],
                legacy_highlights,
                context,
            )
        };
        render::render(&call, strip_enabled);
        // Detach strip sources, prewarm and buffers before destroying their Page.
        drop(call);
        drop(page);
    }
}

#[cfg(feature = "app-test")]
unsafe extern "C" fn legacy_highlights(
    context: *mut c_void,
    page: *mut c_void,
    font: i32,
    left: i32,
    top: i32,
) {
    let call = unsafe { &*context.cast::<RenderCall<'_, '_>>() };
    assert_eq!(call.page.fixture_pointer(), page);
    call.highlights(call.page, font, left, top);
}

#[cfg(all(
    feature = "display-uc8253",
    not(feature = "reader-strips"),
    target_os = "none",
    not(feature = "app-test")
))]
extern "C" {
    pub(super) fn xp_native_reader_source(owner: *mut core::ffi::c_void, operation: u8) -> bool;
}

#[cfg(all(
    feature = "display-uc8253",
    not(feature = "reader-strips"),
    not(feature = "app-test")
))]
mod replay {
    #[cfg(target_os = "none")]
    use super::{actions::Source, pages::xp_epub_page_replay};
    use super::{renderer::FrozenPage, BandStatus, EpubSession};
    #[cfg(target_os = "none")]
    use crate::app::scene::list::{Replay, Use};
    use crate::app::{
        abi::Resources,
        epub::{abi::XpEpubLeaves, render_resources::PageReceipt, section_owner::CachedSection},
    };
    #[cfg(target_os = "none")]
    use core::ffi::c_void;

    pub(super) struct SavedPage {
        section: CachedSection,
        index: u32,
        range: Option<super::super::section_owner::PageRange>,
        receipt: PageReceipt,
        status: Box<BandStatus>,
        leaves: &'static XpEpubLeaves,
        resources: &'static Resources,
    }

    impl SavedPage {
        pub(super) unsafe fn capture(owner: &EpubSession) -> Option<Box<Self>> {
            let access = owner.borrowed_resources();
            let receipt = owner.page_resources(&access).receipt()?;
            let (pos, range) = owner.committed_location();
            let (spine, index) = (pos.spine, pos.page);
            let section =
                CachedSection::open(owner.book(&access)?, spine, owner.resources, owner.leaves)?;
            let mut status = owner.previous_status(&access, &receipt)?;
            if owner.has_clippings() {
                let page = owner.committed_page(&access, &mut false)?;
                status.highlights = owner.prepare_highlights(
                    &access,
                    page.borrow(),
                    receipt.font,
                    receipt.top.into(),
                    receipt.left.into(),
                    true,
                )?;
            }
            let index = index.try_into().ok()?;
            crate::app::stable_owner::allocate(|out: *mut SavedPage| {
                out.write(SavedPage {
                    section,
                    index,
                    range,
                    receipt,
                    status,
                    leaves: owner.leaves,
                    resources: owner.resources,
                });
            })
        }

        unsafe fn reopen(&self) -> Option<Box<FrozenPage>> {
            let page = self
                .section
                .committed_page(self.index, self.range, &mut false)?;
            let bytes = page.borrow().arena();
            let r = &self.receipt;
            let _scan = r.scan(self.leaves, self.resources, bytes)?;
            FrozenPage::prepare(self.resources, bytes, r, &self.status, false)
        }

        /// The current screen may already use another orientation.
        #[inline(never)]
        pub(super) unsafe fn reopen_at(&self, orientation: u8) -> Option<Box<FrozenPage>> {
            let current = crate::page_render::gray::snapshot()?.glyphs.orientation;
            (self.leaves.render_orientation)(orientation);
            let page = self.reopen();
            (self.leaves.render_orientation)(current);
            page
        }
    }

    use super::alloc::boxed::Box;

    use super::super::render_resources::ActionLabels;

    /// Name the callback that lends a committed page. With `labels`, copy the
    /// action labels and name the page without them. Without, name the root
    /// that paints both.
    #[cfg(target_os = "none")]
    #[no_mangle]
    #[inline(never)]
    pub(in crate::app::epub) unsafe extern "C" fn xp_epub_page_actions(
        owner: &EpubSession,
        labels: Option<&mut ActionLabels>,
    ) -> Option<Replay> {
        let access = owner.borrowed_resources();
        let receipt = owner.page_resources(&access).receipt()?;
        let Some(labels) = labels else {
            return Some(xp_epub_reader_replay);
        };
        labels.messages = receipt.messages;
        labels.progress = receipt.progress;
        Some(xp_epub_page_replay)
    }

    #[cfg(target_os = "none")]
    #[inline(never)]
    unsafe fn remember_actions(owner: *mut c_void, labels: &ActionLabels) -> bool {
        let owner = &*owner.cast::<EpubSession>();
        let access = owner.borrowed_resources();
        let resources = owner.page_resources(&access);
        let Some(mut receipt) = resources.receipt() else {
            return false;
        };
        receipt.messages = labels.messages;
        receipt.progress = labels.progress;
        resources.remember(receipt);
        true
    }

    /// The renderer stores this root for the open reader. The caller holds the
    /// render lock. A reader without a committed page lends nothing.
    #[cfg(target_os = "none")]
    #[no_mangle]
    pub(super) unsafe extern "C" fn xp_epub_reader_replay(
        owner: *mut c_void,
        visit: Use,
        context: *mut c_void,
        out: *mut c_void,
        repeat: bool,
    ) -> bool {
        let mut labels = ActionLabels::default();
        let Some(page) = xp_epub_page_actions(&*owner.cast(), Some(&mut labels)) else {
            return false;
        };
        let source = Source {
            owner,
            root: xp_epub_reader_replay,
            page,
            labels,
            remember: remember_actions,
        };
        super::actions::replay(&source, visit, context, out, repeat)
    }

    #[no_mangle]
    unsafe extern "C" fn xp_epub_frozen_rows(
        page: &FrozenPage,
        dst: *mut u8,
        first: u16,
        rows: u16,
    ) -> bool {
        page.paint(dst, first, rows)
    }

    // The C3 target uses the compiler atomic runtime for read-modify-write operations.
    fn add_references(page: &FrozenPage, count: u32) -> u32 {
        #[cfg(target_has_atomic = "32")]
        {
            page.references
                .fetch_add(count, core::sync::atomic::Ordering::AcqRel)
        }
        #[cfg(not(target_has_atomic = "32"))]
        unsafe {
            extern "C" {
                fn __atomic_fetch_add_4(value: *mut u32, count: u32, order: i32) -> u32;
            }
            const ACQ_REL: i32 = 4;
            __atomic_fetch_add_4(page.references.as_ptr(), count, ACQ_REL)
        }
    }

    pub(super) fn retain(page: &FrozenPage) {
        add_references(page, 1);
    }

    // The native sleep bridge keeps the page of a pending toolbar.
    #[no_mangle]
    unsafe extern "C" fn xp_epub_retain_page(page: &FrozenPage) {
        retain(page);
    }

    #[no_mangle]
    pub(in crate::app::epub) unsafe extern "C" fn xp_epub_release_page(page: *mut FrozenPage) {
        if add_references(&*page, 1u32.wrapping_neg()) == 1 {
            drop(Box::from_raw(page));
        }
    }

    // Keep private page types and the reference count inside their owner.
    // These Rust-only loans never cross the legacy replay table.
    #[allow(dead_code)]
    mod sleep {
        use super::*;
        use crate::app::{
            epub::band_geometry::BandGeometry,
            sleep::{Page, Reader, SavedPage as Reopen},
        };
        use core::ptr::NonNull;

        pub(in crate::app) struct Held(NonNull<FrozenPage>);
        impl From<Box<FrozenPage>> for Held {
            fn from(page: Box<FrozenPage>) -> Self {
                Self(NonNull::from(Box::leak(page)))
            }
        }
        impl Drop for Held {
            fn drop(&mut self) {
                unsafe { xp_epub_release_page(self.0.as_ptr()) };
            }
        }
        impl Page for Held {
            fn stride(&self) -> usize {
                BandGeometry::current().stride
            }
            fn height(&self) -> usize {
                BandGeometry::current().height
            }
            fn paint(&self, bytes: &mut [u8], first: u16, count: u16) {
                assert_eq!(bytes.len(), self.stride() * usize::from(count));
                assert!(usize::from(first) + usize::from(count) <= self.height());
                // Like PageRows::band, a broken frozen-page promise is fatal.
                assert!(unsafe { self.0.as_ref().paint(bytes.as_mut_ptr(), first, count) });
            }
        }

        pub(in crate::app) struct Operands(Box<SavedPage>, u8);
        impl Reopen for Operands {
            type Page = Held;
            fn reopen(&self) -> Option<Held> {
                unsafe { self.0.reopen_at(self.1) }.map(Held::from)
            }
        }

        impl Reader for EpubSession {
            type Saved = Operands;
            unsafe fn adopt_retained_page(page: NonNull<core::ffi::c_void>) -> Held {
                Held(page.cast())
            }
            unsafe fn freeze_page_for_sleep(&self, lost_partial: &mut bool) -> Option<Held> {
                unsafe { self.freeze_page(&self.borrowed_resources(), lost_partial) }
                    .map(Held::from)
            }
            unsafe fn save_page_for_sleep(&self) -> Option<Operands> {
                unsafe {
                    Some(Operands(
                        SavedPage::capture(self)?,
                        crate::page_render::gray::snapshot()?.glyphs.orientation,
                    ))
                }
            }
        }
    }
}

#[cfg(all(
    feature = "display-uc8253",
    not(feature = "reader-strips"),
    target_os = "none",
    not(feature = "app-test")
))]
pub(super) use replay::{xp_epub_page_actions, xp_epub_release_page};
#[cfg(all(
    feature = "display-uc8253",
    not(feature = "reader-strips"),
    target_os = "none",
    not(feature = "app-test")
))]
pub(in crate::app::epub) mod actions;
#[cfg(all(
    feature = "display-uc8253",
    not(feature = "reader-strips"),
    target_os = "none",
    not(feature = "app-test")
))]
pub(super) mod pages;
