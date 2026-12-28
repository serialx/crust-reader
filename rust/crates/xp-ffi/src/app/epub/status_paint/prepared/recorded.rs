//! The mutable sample fills fixed operating slots before the first status band.
use super::*;
use crate::app::stable_owner;
use crate::ui_plan::{self, Plan};
use core::{cell::RefCell, mem::size_of};
use xp_ui::scene::{Command, Rect};

struct Output<'a, 't> {
    run: Run<'t>,
    plan: RefCell<&'a mut Plan>,
}
impl StatusOutput for Output<'_, '_> {
    fn metrics(&self) -> &Run<'_> {
        &self.run
    }
    unsafe fn text(&self, font: i32, x: i32, y: i32, value: &[u8]) {
        self.run.record(*self.plan.borrow_mut(), font, x, y, value);
    }
    unsafe fn rect(&self, x: i32, y: i32, w: i32, h: i32) {
        let rect = Rect {
            x: x as i16,
            y: y as i16,
            w: w as i16,
            h: h as i16,
        };
        let target = &self.run.target.glyphs;
        ui_plan::xp_ui_plan_shape(
            *self.plan.borrow_mut(),
            &Command {
                rect,
                ..Command::default()
            },
            target.clip,
            target.orientation,
        );
    }
}
#[derive(Clone, Copy)]
struct Digit {
    bits: *const u8,
    x: i16,
    y: i16,
    w: u8,
    h: u8,
    two_bit: bool,
}
#[derive(Clone, Copy)]
struct Span {
    rect: Rect,
    ink: bool,
}

struct Recorded {
    selected: u32,
    layout: Layout,
    alphabet: Option<Box<Alphabet>>,
    battery: Option<Box<Alphabet>>,
    battery_y: i32,
    title_width: i32,
    choices: Vec<TitleSpace>,
    // Two sensor strings: a u16 percentage and an eight-character clock.
    digits: [Digit; 14],
    digit_count: u8,
    // Seven outline pieces, three bars and eight charging bolt segments.
    spans: [Span; 18],
    span_count: u8,
    bookmark: Option<[u8; 28]>,
    bookmark_x: i16,
    digit_split: u8,
}
impl Recorded {
    unsafe fn create(
        plan: &mut Plan,
        f: &Facts,
        v: &XpEpubStatus,
        target: &Target,
        preview: bool,
    ) -> Option<*mut Self> {
        let mut layout = Layout::new(f);
        let run = Run::new(target, true);
        let mut output = Output {
            run,
            plan: RefCell::new(plan),
        };
        progress(&output, f, v, &mut layout);
        let battery_y = output
            .run
            .battery_y(f.font, layout.text_y, f.battery_height);
        let title = v.title.bytes()?.split(|&c| c == 0).next()?;
        // SmallZ keeps 15 bytes inline. Its longest title scratch adds an ellipsis and NUL.
        let title_scratch = if title.len() > 15 {
            title.len().checked_add(12)?
        } else {
            0
        };
        if !ui_plan::xp_ui_plan_workspace(output.plan.get_mut(), title_scratch) {
            return None;
        }
        let mut whole: SmallZ = SmallZ::new();
        whole.try_reserve(title.len()).ok()?;
        whole.write_joined(&[title]).ok()?;
        let title_width = output.run.width(f.font, whole.as_z());
        drop(whole);
        let sensors = (f.show_battery != 0 && f.show_battery_percent != 0)
            || (f.clock_available != 0 && f.clock_mode != 0);
        let clock = preview
            && f.clock_available != 0
            && f.clock_mode != 0
            && f.clock_12h != 0
            && crate::font_registry::Owner::bitmap_ui(target.fonts, f.font);
        // The percentage can share digits with the clock. Keep its original
        // selection when only the preview clock requests missing file glyphs.
        let battery = if clock && f.show_battery != 0 && f.show_battery_percent != 0 {
            Some(Alphabet::prepare(target, f.font)?)
        } else {
            None
        };
        let alphabet = if sensors {
            Some(Alphabet::capture(target.fonts, f.font, clock)?)
        } else {
            None
        };
        let bookmark = if f.text_lane() && v.bookmarked != 0 {
            Some(*f.bookmark.cast::<[u8; 28]>().as_ref()?)
        } else {
            None
        };
        let ink_bytes =
            (usize::from(sensors) + usize::from(battery.is_some())) * (size_of::<Alphabet>() + 8);
        let (mut top, mut end) = (layout.text_y, layout.text_y + 1);
        for a in alphabet.iter().chain(&battery) {
            let (a_top, a_end) = a.vertical_bounds();
            top = top.min(layout.text_y + a_top);
            end = end.max(layout.text_y + a_end);
        }
        if f.show_battery != 0 {
            top = top.min(battery_y);
            end = end.max(battery_y + f.battery_height.max(10));
        }
        if bookmark.is_some() {
            end = end.max(layout.text_y + 19);
        }
        let control = stable_owner::allocate(|p: *mut Self| {
            ptr::addr_of_mut!((*p).selected).write(u32::MAX);
            ptr::addr_of_mut!((*p).layout).write(layout);
            ptr::addr_of_mut!((*p).alphabet).write(alphabet);
            ptr::addr_of_mut!((*p).battery).write(battery);
            ptr::addr_of_mut!((*p).battery_y).write(battery_y);
            ptr::addr_of_mut!((*p).title_width).write(title_width);
            ptr::addr_of_mut!((*p).choices).write(Vec::new());
            ptr::addr_of_mut!((*p).digits).write_bytes(0, 1);
            ptr::addr_of_mut!((*p).spans).write_bytes(0, 1);
            ptr::addr_of_mut!((*p).digit_count).write(0);
            ptr::addr_of_mut!((*p).span_count).write(0);
            ptr::addr_of_mut!((*p).digit_split).write(0);
            ptr::addr_of_mut!((*p).bookmark).write(bookmark);
            ptr::addr_of_mut!((*p).bookmark_x).write(0);
        })?;
        let t = &target.glyphs;
        let bounds = Rect {
            x: 0,
            y: top.try_into().ok()?,
            w: f.screen_width.try_into().ok()?,
            h: (end - top).try_into().ok()?,
        };
        let p = output.plan.get_mut().layer(
            control,
            ink_bytes,
            bounds,
            t.clip,
            t.orientation,
            Self::paint,
            Self::signature,
        )?;
        let status = &mut *p;
        if !title.is_empty() {
            title_layouts(
                f,
                &layout,
                status.alphabet.as_deref(),
                status.battery.as_deref(),
                title_width,
                bookmark.is_some(),
                |candidate, key, widths| {
                    let scratch = title_scratch.checked_add(widths)?;
                    if !ui_plan::xp_ui_plan_workspace(output.plan.get_mut(), scratch) {
                        return None;
                    }
                    if status.choices.contains(&key) {
                        return Some(());
                    }
                    let start = output.plan.get_mut().begin_group(
                        ptr::addr_of!(status.selected),
                        status.choices.len().try_into().ok()?,
                    )?;
                    if !super::title(&output, f, candidate, v.title, v.y_offset) {
                        return None;
                    }
                    output.plan.get_mut().end_group(start)?;
                    let old = status.choices.capacity();
                    status.choices.try_reserve_exact(1).ok()?;
                    let extra = (status.choices.capacity() - old) * size_of::<TitleSpace>();
                    output
                        .plan
                        .get_mut()
                        .charge(extra + if old == 0 { 8 } else { 0 })?;
                    status.choices.push(key);
                    ui_plan::xp_ui_plan_workspace(output.plan.get_mut(), scratch).then_some(())
                },
            )?;
        }
        Some(p)
    }
    fn digits(&mut self, battery: bool, x: i32, y: i32, text: &[u8]) -> i32 {
        let a = if battery { self.battery.as_ref() } else { None }
            .or(self.alphabet.as_ref())
            .unwrap();
        a.placements(x, y, text, |x, y, bits, w, h, two_bit| {
            self.digits[usize::from(self.digit_count)] = Digit {
                x: x as i16,
                y: y as i16,
                bits,
                w,
                h,
                two_bit,
            };
            self.digit_count += 1;
        });
        a.width(text)
    }
    fn span(&mut self, x: i32, y: i32, w: i32, h: i32, ink: bool) {
        self.spans[usize::from(self.span_count)] = Span {
            rect: Rect {
                x: x as i16,
                y: y as i16,
                w: w as i16,
                h: h as i16,
            },
            ink,
        };
        self.span_count += 1;
    }

    unsafe fn bind(&mut self, f: &Facts, layout_percent: u16) {
        self.digit_count = 0;
        self.span_count = 0;
        let mut layout = self.layout;
        if f.show_battery != 0 {
            let mut width = 0;
            if f.show_battery_percent != 0 {
                let pct = status::progress_text(0, 0, f32::from(f.battery_percent), false, true);
                width = self.digits(
                    true,
                    layout.left + f.battery_width + 4,
                    layout.text_y,
                    pct.as_z(),
                );
                if layout_percent != f.battery_percent {
                    let label = status::progress_text(0, 0, f32::from(layout_percent), false, true);
                    width = self
                        .battery
                        .as_ref()
                        .or(self.alphabet.as_ref())
                        .unwrap()
                        .width(label.as_z());
                }
            }
            xp_ui::battery::spans(
                self,
                f,
                layout.left,
                self.battery_y,
                Self::span,
                |status, x, y| status.span(x, y, 1, 1, true),
            );
            layout.battery(f.battery_width, width, f.show_battery_percent != 0);
        }
        self.digit_split = self.digit_count;
        if f.clock_available != 0 && f.clock_mode != 0 && f.clock_valid != 0 {
            let x = layout.clock(
                self.alphabet.as_ref().unwrap().width(&f.clock),
                f.clock_mode,
            );
            self.digits(false, x, layout.text_y, &f.clock);
        }
        if self.bookmark.is_some() {
            self.bookmark_x = layout.bookmark() as i16;
        }
        let chosen = space(&layout, f, self.title_width);
        self.selected = self
            .choices
            .iter()
            .position(|&key| key == chosen)
            .map_or(u32::MAX, |i| i as u32);
    }
    unsafe fn signature(owner: *const (), hash: &mut ui_plan::Signature) {
        let this = &*owner.cast::<Self>();
        hash.bytes(&[this.digit_count, this.digit_split, this.span_count]);
        for d in &this.digits[..usize::from(this.digit_count)] {
            hash.bytes(&d.x.to_le_bytes());
            hash.bytes(&d.y.to_le_bytes());
            hash.bytes(&[d.w, d.h, d.two_bit as u8]);
            hash.coverage(
                d.bits,
                usize::from(d.w) * usize::from(d.h) * (1 + usize::from(d.two_bit)),
            );
        }
        for span in &this.spans[..usize::from(this.span_count)] {
            hash.rect(span.rect);
            hash.bytes(&[span.ink as u8]);
        }
        hash.bytes(&[this.bookmark.is_some() as u8]);
        if let Some(bits) = &this.bookmark {
            hash.bytes(&this.bookmark_x.to_le_bytes());
            hash.bytes(&this.layout.text_y.to_le_bytes());
            hash.bytes(bits);
        }
    }
    unsafe fn paint(owner: *mut (), t: &GlyphTarget, bytes: &mut [u8]) {
        let this = &*owner.cast::<Self>();
        let mut surface = Surface::from_validated(t, bytes);
        let draw = |surface: &mut Surface<'_>, digits: &[Digit]| {
            for d in digits {
                if !t.intersects_strip(
                    d.x.into(),
                    d.y.into(),
                    i32::from(d.x) + i32::from(d.w) - 1,
                    i32::from(d.y) + i32::from(d.h) - 1,
                ) {
                    continue;
                }
                let bits = usize::from(d.w) * usize::from(d.h) * if d.two_bit { 2 } else { 1 };
                surface.draw_bitmap_at(
                    slice::from_raw_parts(d.bits, bits.div_ceil(8)),
                    d.x,
                    d.y,
                    d.w,
                    d.h,
                    d.two_bit,
                );
            }
        };
        draw(&mut surface, &this.digits[..usize::from(this.digit_split)]);
        for span in &this.spans[..usize::from(this.span_count)] {
            let r = span.rect;
            surface.fill(r.x.into(), r.y.into(), r.w.into(), r.h.into(), span.ink);
        }
        draw(
            &mut surface,
            &this.digits[usize::from(this.digit_split)..usize::from(this.digit_count)],
        );
        if let Some(bits) = &this.bookmark {
            for row in 0..14 {
                for x in 0..16 {
                    let black = bits[row * 2 + x / 8] & (0x80 >> (x % 8)) != 0;
                    surface.pixel(
                        i32::from(this.bookmark_x) + x as i32,
                        this.layout.text_y + 5 + row as i32,
                        black,
                    );
                }
            }
        }
    }
}
#[no_mangle]
unsafe extern "C" fn xp_ui_plan_status(
    plan: &mut Plan,
    f: &Facts,
    v: &XpEpubStatus,
    target: &Target,
) -> *mut Recorded {
    record(plan, f, v, target, None)
}
// The native list host supplies the display geometry while preparing the
// caption. The sample is the prefix of the live Rust owner. Only that prefix
// is copied into a detached replay, never the plan's temporary binding.
#[repr(C)]
#[derive(Default)]
struct Sample {
    facts: Facts,
    layout_percent: u16,
    caption_x: i16,
    caption_y: i16,
}
#[repr(C)]
#[derive(Default)]
pub(crate) struct Preview {
    sample: Sample,
    pending: *mut Recorded,
}
#[repr(C)]
pub(crate) struct Draw {
    capture: *mut Preview,
    frozen: *const Sample,
    title: *const core::ffi::c_char,
}
// StatusPreviewBands.cpp defines both.
extern "C" {
    fn xp_native_preview_hints() -> i32;
    fn xp_native_preview_sample(sample: *mut Sample);
}
impl Preview {
    /// The bytes that a detached list copies. They begin at the address of the preview.
    pub(crate) const SAMPLE_BYTES: usize = size_of::<Sample>();

    /// The preview shows digits that change with the battery or the clock.
    pub(crate) fn digits(&self) -> bool {
        let f = &self.sample.facts;
        (f.show_battery != 0 && f.show_battery_percent != 0)
            || (f.clock_available != 0 && f.clock_mode != 0)
    }
    /// Forget the preview of an earlier recording.
    pub(crate) fn reset(&mut self) {
        self.pending = ptr::null_mut();
    }
    #[cfg(all(feature = "display-uc8253", target_os = "none"))]
    /// Choose the position of the caption and the preview for a new picture.
    #[inline(never)]
    pub(crate) unsafe fn place(&mut self) -> (i16, i16) {
        use crate::app::epub::abi::StatusPhase;
        use xp_core::i18n::ids::STR_PREVIEW;
        let Some(app) = crate::app::app() else {
            return (0, 0);
        };
        let f = &mut self.sample.facts;
        // Prepare only captures layout. Preview::sample still reads the live
        // sensors after installation, before the first transfer.
        let hints = xp_native_preview_hints();
        app.epub.sample_status_facts(f, StatusPhase::Prepare);
        f.bookmark = ptr::null();
        let label = app.resources.translate(STR_PREVIEW);
        let width = app.resources.text_width(label, f.estimate_font, 0);
        (self.sample.caption_x, self.sample.caption_y) = xp_ui::battery::preview(f, hints, width);
        (self.sample.caption_x, self.sample.caption_y)
    }
    pub(crate) unsafe fn caption(sample: *const u8) -> (i16, i16) {
        let sample = &*sample.cast::<Sample>();
        (sample.caption_x, sample.caption_y)
    }
    /// Record the preview below its caption. `sample` fills it after the installation.
    #[inline(never)]
    pub(crate) unsafe fn record(&mut self, plan: &mut Plan) -> bool {
        Draw {
            title: title(&self.sample.facts),
            capture: self,
            frozen: ptr::null(),
        }
        .record(plan)
    }
    /// Record a shown preview again from the first bytes of its owner or their copy.
    #[inline(never)]
    pub(crate) unsafe fn repeat(sample: *const u8, plan: &mut Plan) -> bool {
        let frozen = sample.cast::<Sample>();
        Draw {
            title: title(&(*frozen).facts),
            capture: ptr::null_mut(),
            frozen,
        }
        .record(plan)
    }
    /// Read the battery and the clock. False means that the plan has no preview.
    pub(crate) unsafe fn sample(&mut self) -> bool {
        if self.pending.is_null() {
            return false;
        }
        xp_native_preview_sample(&mut self.sample);
        self.commit();
        true
    }
    pub(crate) unsafe fn commit(&mut self) {
        let pending = core::mem::take(&mut self.pending);
        if let Some(status) = pending.as_mut() {
            status.bind(&self.sample.facts, self.sample.layout_percent);
        }
    }
}

fn title(facts: &Facts) -> *const core::ffi::c_char {
    use xp_core::i18n::ids::{STR_EXAMPLE_BOOK, STR_EXAMPLE_CHAPTER};
    let id = match facts.title_mode {
        0 => STR_EXAMPLE_BOOK,
        1 => STR_EXAMPLE_CHAPTER,
        _ => return c"".as_ptr(),
    };
    let Some(app) = crate::app::app() else {
        return c"".as_ptr();
    };
    unsafe { app.resources.translate(id) }.data.cast()
}

impl Draw {
    #[inline(never)]
    pub(crate) unsafe fn record(&mut self, plan: &mut Plan) -> bool {
        let title = Text::from_terminated(
            core::ffi::CStr::from_ptr(core::mem::take(&mut self.title)).to_bytes_with_nul(),
        );
        let mut target = core::mem::MaybeUninit::uninit();
        if crate::page_render::direct::xp_native_render_target(target.as_mut_ptr()) != 0 {
            let t = target.assume_init_mut();
            t.glyphs.scanning = crate::font_runtime::scanning(t.fonts);
        }
        let target = target.assume_init_ref();
        // Keep the original list budget for live capture and detached replay.
        let workspace = size_of::<Facts>() + 20;
        if let Some(saved) = self.frozen.as_ref() {
            let p = preview(plan, &saved.facts, title, target, workspace);
            let Some(status) = p.as_mut() else {
                return false;
            };
            status.bind(&saved.facts, saved.layout_percent);
        } else {
            let capture = &mut *self.capture;
            capture.pending = preview(plan, &capture.sample.facts, title, target, workspace + 8);
            if capture.pending.is_null() {
                self.capture = core::ptr::null_mut();
                return false;
            }
        }
        true
    }
    pub(crate) fn requested(&self) -> bool {
        !self.title.is_null()
    }
}

unsafe fn preview(
    plan: &mut Plan,
    facts: &Facts,
    title: Text,
    target: &Target,
    workspace: usize,
) -> *mut Recorded {
    // The preview draws its sample progress separately, before recording
    // the status text. Late clock and battery sampling still binds at commit.
    let mut layout = *facts;
    layout.bar_mode = 2;
    if let Some(rect) = xp_ui::settings::view::preview_bar(facts) {
        if !ui_plan::xp_ui_plan_shape(
            plan,
            &Command {
                rect,
                ..Command::default()
            },
            target.glyphs.clip,
            target.glyphs.orientation,
        ) {
            return ptr::null_mut();
        }
    }
    let sample = XpEpubStatus {
        title,
        book_progress: 75.0,
        page: 8,
        pages: 32,
        y_offset: 0,
        bookmarked: 0,
        building: 0,
    };
    record(plan, &layout, &sample, target, Some(workspace))
}
unsafe fn record(
    plan: &mut Plan,
    f: &Facts,
    v: &XpEpubStatus,
    target: &Target,
    preview_workspace: Option<usize>,
) -> *mut Recorded {
    if plan.charge(preview_workspace.unwrap_or(0)).is_none() {
        plan.refuse();
        return ptr::null_mut();
    }
    match Recorded::create(plan, f, v, target, preview_workspace.is_some()) {
        Some(p) if ui_plan::xp_ui_plan_ready(plan) => p,
        _ => {
            plan.refuse();
            ptr::null_mut()
        }
    }
}
