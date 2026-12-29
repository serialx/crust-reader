//! The common leaves of a recorded list: text, header, footer and icon.
//!
//! The recorder of a screen looks up its operand and calls `draw`. It draws other
//! leaves itself, inside `scoped` if they go through the native renderer. The caller
//! holds the render lock and lends the operands for the call only.
use super::target;
use crate::{
    app::{abi, epub::children::list::HeaderSample, hints, text_paint},
    ui_plan::{xp_ui_plan_image, xp_ui_plan_ready, Image, Plan},
};
use core::{ffi::c_void, mem::MaybeUninit, ptr};
use xp_core::glyph::Clip;
use xp_ui::scene::{Command, Rect};

/// Null pointers stand for a missing title, label or cut. The texts end with a NUL.
#[derive(Clone, Copy)]
pub(in crate::app) struct Header {
    pub(in crate::app) title: *const u8,
    pub(in crate::app) trailing: *const u8,
    /// The saved cut of the title. Only the first picture of a screen may change it.
    pub(in crate::app) cut: *mut Command,
    pub(in crate::app) back: bool,
    /// The rectangle of the theme instead of the one of the command.
    pub(in crate::app) theme_rect: bool,
    /// The search icon at the right side.
    pub(in crate::app) search: bool,
}
impl Header {
    /// A title with a back button.
    pub(in crate::app) fn titled(title: *const u8) -> Self {
        Self {
            title,
            trailing: ptr::null(),
            cut: ptr::null_mut(),
            back: true,
            theme_rect: false,
            search: false,
        }
    }
}

/// A leaf that the screen draws itself. A sleep copy owns `text` and keeps `words`.
#[derive(Clone, Copy)]
pub(in crate::app) struct Custom {
    /// Gets this leaf, the plan and the command with its clip.
    pub(in crate::app) draw:
        unsafe extern "C" fn(*const c_void, *mut c_void, &Command, Rect) -> bool,
    pub(in crate::app) text: abi::Text,
    pub(in crate::app) words: [u32; 2],
}

/// The texts belong to the caller. A sleep copy replaces them with its own.
#[derive(Clone, Copy)]
pub(in crate::app) enum Leaf {
    /// Draws nothing and succeeds.
    Nothing,
    /// The font, box and paint come from the command.
    Text(abi::Text),
    Header(Header),
    /// Four labels in the order back, confirm, previous, next. `mapped` labels are
    /// in the order of the buttons already.
    Footer {
        labels: [abi::Text; 4],
        mapped: bool,
    },
    /// A square one-bit mask, scaled into the box of the command. White if its paint
    /// is 1. `scene_clip` does not narrow the clip to that box.
    Icon {
        bits: *const u8,
        size: u16,
        scene_clip: bool,
    },
    /// A sub-header of the theme, or help text without a trailing label. The label
    /// at the right side can be null.
    Caption {
        label: *const u8,
        trailing: *const u8,
        help: bool,
    },
    Custom(Custom),
}
impl Leaf {
    /// A text that ends with a NUL. Null is no leaf.
    pub(in crate::app) unsafe fn label(text: *const u8) -> Option<Self> {
        (!text.is_null()).then(|| Self::Text(abi::Text::from_bytes(terminated(text))))
    }
}
pub(super) unsafe fn terminated<'a>(text: *const u8) -> &'a [u8] {
    core::ffi::CStr::from_ptr(text.cast()).to_bytes()
}

/// UI_10_FONT_ID in BuiltinFontIds.h.
const LINE_FONT: i32 = 1322569422;
type Scope = MaybeUninit<[usize; 8]>;
extern "C" {
    fn xp_native_list_scope_begin(storage: *mut Scope, plan: *mut c_void, clip: *const Rect);
    fn xp_native_list_scope_end(storage: *mut Scope);
    fn xp_native_list_status(out: *mut HeaderSample);
    pub(in crate::app) fn xp_native_list_style(width: &mut i16) -> u8;
}

/// The status of this update, for a header that a screen draws itself.
pub(in crate::app) unsafe fn status(sample: &mut Option<HeaderSample>) -> HeaderSample {
    match sample {
        Some(reading) => *reading,
        None => {
            let out = sample.insert(HeaderSample::default());
            xp_native_list_status(out);
            *out
        }
    }
}

/// Record what `draw` paints with the native renderer or the theme. The renderer
/// uses `clip` as it is, also if `draw` turns the screen, as the button hints do.
/// Scopes do not nest.
#[inline(always)]
pub(in crate::app) unsafe fn scoped<R>(
    plan: *mut Plan,
    clip: Option<&Rect>,
    draw: impl FnOnce() -> R,
) -> R {
    let mut storage = Scope::uninit();
    let clip = clip.map_or(ptr::null(), ptr::from_ref);
    xp_native_list_scope_begin(&mut storage, plan.cast(), clip);
    let result = draw();
    xp_native_list_scope_end(&mut storage);
    result
}

// The render lock pins the native facts and font generation through this pass.
extern "C" {
    fn xp_native_header_facts(out: &mut xp_ui::header::passive::Measured, theme_rect: bool)
        -> bool;
    fn xp_native_header_clock(out: &mut xp_ui::header::passive::Measured);
    fn xp_native_header_clip(clip: Rect);
    fn xp_native_header_hit(back: Rect);
    static XP_HEADER_ICONS: [*const u8; 3];
}

// The definition already published Back at preparation. Library and its sleep
// copy record one image per button. Other plans retain the per-pixel charge.
#[inline(never)]
pub(in crate::app) unsafe fn xp_native_header_actions(
    back: Rect,
    search: Rect,
    refresh: Rect,
    library: bool,
    record: bool,
) {
    use crate::app::icons::{mask, Mode};
    if !library {
        xp_native_header_hit(back);
    }
    if back.w == 0 && search.w == 0 && refresh.w == 0 {
        return;
    }
    let mut page = MaybeUninit::uninit();
    crate::page_render::direct::xp_native_render_target(page.as_mut_ptr());
    let page = page.assume_init_mut();
    let plan = (text_paint::XP_APP_TEXT_FACTS.plan)(page.native);
    for (button, bits) in [back, search, refresh].into_iter().zip(XP_HEADER_ICONS) {
        if button.w != 0 {
            let area = Rect {
                x: button.x + (button.w - 32) / 2,
                y: button.y + (button.h - 32) / 2,
                w: 32,
                h: 32,
            };
            let mode = if record { Mode::Toolbar } else { Mode::List };
            mask(&mut page.glyphs, bits, 32, area, true, mode, plan);
        }
    }
}

// Definition geometry passes no clock. It keeps the current clip and samples the clock policy only.
#[inline(never)]
pub(in crate::app) unsafe fn xp_native_header_measure(
    out: &mut xp_ui::header::passive::Measured,
    title: *const u8,
    trailing: *const u8,
    percent: *const u8,
    clock: *const u8,
    theme_rect: bool,
    clip: Rect,
) {
    use crate::{
        font_registry::Owner, page_render::direct::xp_native_render_target, text_run::Run,
    };
    let mut target = MaybeUninit::uninit();
    let cache = xp_native_render_target(target.as_mut_ptr()) != 0;
    let run = Run::new(target.assume_init_ref(), cache);
    out.title_font = 1831230762;
    out.line = run.height(out.title_font) as i16;
    let compact = xp_native_header_facts(out, theme_rect);
    out.label_line = run.height(out.label_font) as i16;
    if let Some(face) = Owner::data(run.target.fonts, out.title_font, 0).as_ref() {
        let cell = i32::from(face.advance_y);
        if cell > 0 {
            let raw = crate::font::xp_font_lookup(face, b'H'.into());
            if !raw.is_null() {
                let g = face.decode(raw);
                if !face.glyph_miss_ctx.is_null()
                    && !(text_paint::XP_APP_TEXT_FACTS.plan)(run.target.native).is_null()
                {
                    crate::font_runtime::screen::xp_font_screen_page_pixels(
                        run.target.fonts,
                        out.title_font,
                        c"H".as_ptr(),
                        1,
                    );
                }
                let drop = 2 * (face.ascender - i32::from(g.top)) + i32::from(g.height) - cell;
                out.drop = ((drop * i32::from(out.line) + cell) / (2 * cell)) as i16;
            }
        }
    }
    let ink = |font, style, text: &[u8]| {
        let w = run.width_styled(font, text, style) as i16;
        let (y, h) = text_paint::ink(&run, font, style, text, true);
        Rect { x: 0, y, w, h }
    };
    if clock.is_null() {
        xp_native_header_clock(out);
    } else if *clock != 0 {
        out.clock_ink = ink(out.label_font, 0, terminated(clock));
        if compact && !title.is_null() {
            let title = terminated(title);
            out.title_ink = if title.is_ascii() {
                ink(out.title_font, 1, title)
            } else {
                Rect {
                    h: out.line,
                    ..Rect::default()
                }
            };
        }
    }
    if out.show_percent && !percent.is_null() {
        out.percent_ink = ink(out.label_font, 0, terminated(percent));
    }
    if !title.is_null() && !trailing.is_null() {
        out.trailing_width = run.width(out.label_font, terminated(trailing)) as i16;
    }
    if !clock.is_null() {
        xp_native_header_clip(clip);
    }
}

/// Record one leaf. False tells that the plan or a block was refused.
///
/// `sample` holds the battery and the clock of the header. The first header of an
/// update fills it. A replay passes the sample of the picture that it repeats.
pub(in crate::app) unsafe fn draw(
    plan: *mut Plan,
    command: &Command,
    clip: Rect,
    leaf: &Leaf,
    sample: &mut Option<HeaderSample>,
) -> bool {
    let drawn = match *leaf {
        Leaf::Nothing => return true,
        Leaf::Text(value) => {
            text(plan, command, clip, value);
            true
        }
        Leaf::Header(ref h) => header(plan, command, clip, h, sample, Source::List),
        Leaf::Footer { ref labels, mapped } => {
            footer(plan, &clip, labels, mapped);
            true
        }
        Leaf::Icon {
            bits,
            size,
            scene_clip,
        } => {
            let clip = if scene_clip {
                clip
            } else {
                inside(clip, command.rect)
            };
            icon(plan, command, clip, bits, size);
            true
        }
        // Keep the caption temporaries off the header and footer paths.
        Leaf::Caption {
            label,
            trailing,
            help,
        } => scoped(
            plan,
            Some(&clip),
            #[inline(never)]
            move || {
                let Some(app) = crate::app::app() else {
                    return false;
                };
                let mut screen_width = 0;
                let theme = xp_ui::theme::Theme::installed(xp_native_list_style(&mut screen_width));
                let caption = xp_ui::caption::Caption {
                    rect: command.rect,
                    theme,
                    screen_width,
                };
                let bytes = |p: *const u8| core::ffi::CStr::from_ptr(p.cast()).to_bytes_with_nul();
                caption
                    .paint(
                        bytes(label),
                        (!trailing.is_null()).then(|| bytes(trailing)),
                        help,
                        |font, s| {
                            app.resources
                                .text_width(abi::Text::from_terminated(s), font, 0)
                        },
                        |font, _, x, y, _, s| {
                            let c = Command {
                                font,
                                rect: Rect { x, y, w: 0, h: 0 },
                                ..Default::default()
                            };
                            text_paint::paint(&c, clip, abi::Text::from_terminated(s))
                        },
                        |r| crate::app::scene::shape(&crate::app::wifi::paint::underline(r)),
                    )
                    .is_ok()
            },
        ),
        Leaf::Custom(ref own) => (own.draw)(ptr::from_ref(own).cast(), plan.cast(), command, clip),
    };
    drawn && xp_ui_plan_ready(&*plan)
}

#[inline(never)]
unsafe fn text(plan: *mut Plan, command: &Command, clip: Rect, value: abi::Text) {
    scoped(plan, None, || text_paint::paint(command, clip, value));
}

/// Only the active Library lends staging memory and publishes hit rectangles.
pub(in crate::app) enum Source<'a> {
    List,
    LibrarySleep,
    Library(&'a mut crate::app::library_list::session::HeaderHits, bool),
}

#[inline(never)]
pub(in crate::app) unsafe fn header(
    plan: *mut Plan,
    command: &Command,
    clip: Rect,
    h: &Header,
    sample: &mut Option<HeaderSample>,
    source: Source,
) -> bool {
    use xp_ui::header::passive::{home_title, Content, Layout, Measured};
    use xp_ui::network::wifi_resources::SmallZ;
    struct Frame {
        facts: Measured,
        layout: Layout,
        sample: HeaderSample,
        buf: [u8; 7],
    }
    const { assert!(core::mem::size_of::<Frame>() <= 96 * core::mem::size_of::<usize>()) };
    let mut screen_width = 0;
    let kind = xp_native_list_style(&mut screen_width);
    let library = !matches!(source, Source::List);
    // An untitled Home has no Back button but still needs the status indicators.
    if !library && h.back && h.title.is_null() && kind == 3 {
        sample.get_or_insert_default();
        return true;
    }
    let Some(app) = crate::app::app() else {
        return false;
    };
    // SAFETY: These fields are integers, booleans and arrays thereof. Library
    // lends its aligned capture scratch exclusively for this recording.
    const { assert!(core::mem::align_of::<Frame>() <= core::mem::align_of::<usize>()) };
    let mut owned;
    // The sleep copy must reproduce the same icon and battery operations as
    // the displayed Library. Only the live header can lend scratch or publish hits.
    let record = library;
    let mut publish = None;
    let mut frame = if let Source::Library(hits, first) = source {
        if first {
            publish = Some((&mut hits.controls, &mut hits.count));
        }
        let p = hits.scratch.as_mut_ptr().cast::<Frame>();
        p.write_bytes(0, 1);
        Some(&mut *p)
    } else {
        owned = crate::app::stable_owner::allocate(|p: *mut Frame| p.write_bytes(0, 1));
        owned.as_deref_mut()
    };
    // A refused frame never samples the battery. Leave the scope and title
    // buffer in the painter so the power probe does not carry either one.
    if let Some(frame) = &mut frame {
        frame.facts.rect = command.rect;
        let reading = &mut frame.sample;
        *reading = status(sample);
    }
    frame.is_some_and(
        #[inline(never)]
        move |frame| {
            let mut fitted = SmallZ::new();
            let Frame {
                facts,
                layout,
                sample: reading,
                buf,
            } = frame;
            let level = xp_ui::header::percent_label(buf, reading.percentage);
            let clock = reading.clock.split(|&c| c == 0).next().unwrap_or_default();
            scoped(plan, None, || {
                xp_native_header_measure(
                    facts,
                    h.title,
                    h.trailing,
                    level.as_ptr(),
                    reading.clock.as_ptr(),
                    h.theme_rect,
                    clip,
                );
                facts.prepare(
                    &Content {
                        theme: xp_ui::theme::Theme::installed(kind),
                        title: !h.title.is_null(),
                        trailing: !h.trailing.is_null(),
                        clock: !clock.is_empty(),
                        back: if library {
                            command.style & 1 != 0
                        } else {
                            h.back
                        },
                        search: if library {
                            command.style & 2 != 0
                        } else {
                            h.search
                        },
                        library,
                        refresh: library && command.style & 4 != 0,
                    },
                    layout,
                );
                let mut title = if h.title.is_null() {
                    &[][..]
                } else {
                    terminated(h.title)
                };
                let c = &mut layout.title;
                // Home may have no saved cut when there is no SD metric session.
                // The SD path still uses the renderer's glyph probes in text_paint.
                let fit_bitmap = h.cut.is_null()
                    && !library
                    && !h.back
                    && !title.is_empty()
                    && crate::font_sd::control(app.resources.font_owner.get().cast())
                        .face(c.font)
                        .is_none();
                if c.rect.w > 0 && c.rect.h > 0 && (!h.cut.is_null() || fit_bitmap) {
                    let Some(line) = home_title(
                        &mut fitted,
                        h.cut.as_mut(),
                        c,
                        facts.generation,
                        title,
                        |s| {
                            app.resources
                                .text_width(abi::Text::from_bytes(s), c.font, c.style)
                        },
                    ) else {
                        return false;
                    };
                    c.kind = xp_ui::scene::Kind::Text as u8;
                    title = line;
                }
                crate::app::scene::shape(&layout.panel);
                if layout.rule.rect.h > 0 {
                    crate::app::scene::shape(&layout.rule)
                }
                xp_native_header_actions(
                    layout.back,
                    layout.search,
                    layout.refresh,
                    library,
                    record,
                );
                if layout.trailing.rect.w > 0 && layout.trailing.rect.h > 0 {
                    text_paint::paint(
                        &layout.trailing,
                        clip,
                        abi::Text::from_bytes(terminated(h.trailing)),
                    );
                }
                if c.rect.w > 0 && c.rect.h > 0 {
                    text_paint::paint(c, clip, abi::Text::from_bytes(title));
                }
                if let Some(rect) =
                    layout.battery(reading.percentage, reading.charging != 0, record, |cmd| {
                        crate::app::scene::shape(&cmd)
                    })
                {
                    let image = Image {
                        bits: xp_ui::header::BOLT.as_ptr(),
                        rect,
                        width: 5,
                        height: 8,
                        mode: 0,
                        rotation: 0,
                        flags: 2,
                    };
                    let bounds = Clip {
                        left: clip.x.into(),
                        top: clip.y.into(),
                        right: i32::from(clip.x) + i32::from(clip.w),
                        bottom: i32::from(clip.y) + i32::from(clip.h),
                    };
                    xp_ui_plan_image(&mut *plan, &image, bounds, facts.orientation, true);
                }
                if layout.level.rect.w > 0 {
                    text_paint::paint(&layout.level, clip, abi::Text::from_bytes(level))
                }
                if layout.clock.rect.w > 0 {
                    text_paint::paint(&layout.clock, clip, abi::Text::from_bytes(clock))
                }
                if let Some((controls, count)) = publish {
                    *count = 0;
                    let mut slots = controls.iter_mut();
                    layout.hits(facts, |action, rect| {
                        if let Some(slot) = slots.next() {
                            slot.rect = rect;
                            slot.action = action;
                            *count += 1;
                        }
                    });
                }
                true
            })
        },
    )
}

#[inline(never)]
unsafe fn footer(plan: *mut Plan, clip: &Rect, labels: &[abi::Text; 4], mapped: bool) {
    let Some(app) = crate::app::app() else { return };
    scoped(plan, Some(clip), || {
        hints::paint_ordered(app.resources, labels, None, mapped)
    });
}

/// Record a mask as one image, as the SDK target of a native list does.
#[inline(never)]
unsafe fn icon(plan: *mut Plan, command: &Command, clip: Rect, bits: *const u8, size: u16) {
    const CONTAIN: u8 = 2;
    const MASK: u8 = 1;
    const WHITE: u8 = 2;
    let r = command.rect;
    if bits.is_null() || r.w <= 0 || r.h <= 0 {
        return;
    }
    let image = Image {
        bits,
        rect: r,
        width: size,
        height: size,
        mode: CONTAIN,
        rotation: 0,
        flags: if command.paint == 1 {
            MASK | WHITE
        } else {
            MASK
        },
    };
    let clip = Clip {
        left: clip.x.into(),
        top: clip.y.into(),
        right: i32::from(clip.x) + i32::from(clip.w),
        bottom: i32::from(clip.y) + i32::from(clip.h),
    };
    let borrow = (text_paint::XP_APP_TEXT_FACTS.flash)(bits);
    xp_ui_plan_image(
        &mut *plan,
        &image,
        clip,
        target().glyphs.orientation,
        borrow,
    );
}

/// The part of the clip in `rect`. An empty clip gives the rectangle, and a clip
/// outside of it stays as it is.
pub(in crate::app) fn inside(clip: Rect, rect: Rect) -> Rect {
    if clip.w <= 0 || clip.h <= 0 {
        return rect;
    }
    let right = |r: Rect| i32::from(r.x) + i32::from(r.w);
    let bottom = |r: Rect| i32::from(r.y) + i32::from(r.h);
    let (x, y) = (clip.x.max(rect.x), clip.y.max(rect.y));
    let w = right(clip).min(right(rect)) - i32::from(x);
    let h = bottom(clip).min(bottom(rect)) - i32::from(y);
    if rect.w <= 0 || rect.h <= 0 || w <= 0 || h <= 0 {
        return clip;
    }
    Rect {
        x,
        y,
        w: w as i16,
        h: h as i16,
    }
}

/// Record one line of UI_10 text at a place that the screen measured itself.
#[inline(never)]
pub(in crate::app) unsafe fn line(
    plan: *mut Plan,
    command: &Command,
    clip: Rect,
    (x, y): (i16, i16),
    value: abi::Text,
) -> bool {
    let mut line = Command {
        font: LINE_FONT,
        max_lines: 0,
        paint: 0,
        style: 0,
        ..*command
    };
    (line.rect.x, line.rect.y) = (x, y);
    text(plan, &line, clip, value);
    xp_ui_plan_ready(&*plan)
}
