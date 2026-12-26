//! Splash paints synchronously on entry. The crash report belongs to the render task.
extern crate alloc;
use super::{
    abi,
    resources::Text,
    scene::{self, SimpleScreen},
    stable_owner,
    text_fit::{Fit, Measure},
    App, Owner, Transition,
};
use core::{
    cell::UnsafeCell,
    ffi::{c_void, CStr},
    mem::MaybeUninit,
    ptr,
};
use xp_core::i18n::ids::*;
use xp_ui::{
    boot::{self, view},
    ffi::Paint,
    model::{self, Input},
    scene::{Arena, Command, Refresh},
};

#[repr(C)]
struct BootMetrics {
    width: i16,
    height: i16,
    side: i16,
    top: i16,
    header: i16,
    spacing: i16,
}

unsafe extern "C" {
    static XP_BOOT_VERSION: *const u8;
    static XP_BOOT_PRODUCT: *const u8;
    safe fn xp_boot_metrics() -> BootMetrics;
    safe fn xp_boot_panic() -> *const u8;
    safe fn logStartupActivity(crash: bool, entering: bool);
    fn xp_boot_forget(slot: *mut c_void);
    safe fn xp_boot_failed() -> !;
}

fn screen_layout() -> view::Layout {
    let m = xp_boot_metrics();
    view::Layout {
        screen: xp_ui::scene::Rect {
            x: 0,
            y: 0,
            w: m.width,
            h: m.height,
        },
        // UI_10_FONT_ID and SMALL_FONT_ID in BuiltinFontIds.h.
        title_font: 1322569422,
        small_font: -1769521860,
        side_padding: m.side,
        top_padding: m.top,
        header_height: m.header,
        spacing: m.spacing,
        ..view::Layout::default()
    }
}

#[cfg(any(
    not(feature = "band-only"),
    all(feature = "display-uc8253", target_os = "none")
))]
pub(super) fn version() -> &'static CStr {
    // SAFETY: StartupResources supplies the terminated CROSSPOINT_VERSION literal.
    unsafe { CStr::from_ptr(XP_BOOT_VERSION.cast()) }
}

// Replay borrows only the receipt and the boot-lifetime panic label.
// The render lock serializes replacement, replay and exit.
pub(super) enum Startup {
    Splash,
    Crash(UnsafeCell<[MaybeUninit<u32>; 20]>),
}

pub(super) fn facts() -> abi::LegacyFacts {
    // Neither name was identified as a special activity by the legacy shell.
    abi::LegacyFacts {
        kind: u8::MAX,
        reader: 0,
        remote_input: 0,
        prevent_sleep: 0,
        exclusive_storage: 0,
        skip_delay: 0,
        input_over_page: 0,
    }
}

#[inline(never)]
pub(super) fn create(kind: u8) -> Option<Owner> {
    let screen = match kind {
        abi::BOOT => Startup::Splash,
        abi::CRASH => Startup::Crash(UnsafeCell::new([MaybeUninit::zeroed(); 20])),
        _ => return None,
    };
    unsafe { stable_owner::allocate::<Startup>(|p| p.write(screen)) }
        .map(|s| Owner::Startup(s.into()))
}

impl Startup {
    #[inline(never)]
    pub(super) fn enter(&self, app: &App) {
        logStartupActivity(matches!(self, Self::Crash(_)), true);
        match self {
            Self::Splash => {
                let mut commands = [Command::default(); 5];
                let labels = splash_labels(app);
                present(
                    app,
                    SimpleScreen::Splash,
                    layout(app, view::SPLASH),
                    &mut commands,
                    &labels,
                    ptr::null_mut(),
                );
            }
            // SAFETY: entry runs on the loop task after releasing the render lock.
            Self::Crash(_) => unsafe { (app.epub.child_selection_physical.wait_paint)() },
        }
    }

    pub(super) fn exit(&self) {
        logStartupActivity(matches!(self, Self::Crash(_)), false);
        if let Self::Crash(slot) = self {
            // SAFETY: exit holds the render lock and the receipt lives through withdrawal.
            unsafe { xp_boot_forget(slot.get().cast()) };
        }
    }

    #[inline(never)]
    pub(super) fn input(&self, app: &App) {
        if let Self::Crash(_) = self {
            // A contact release or a long press alone is not a completed tap.
            let mut input = Input::default();
            if unsafe { app.epub.back_pressed() } {
                input.pressed = model::BACK;
            } else {
                input.action = unsafe { (app.epub.input_screen_tap)(&mut 0, &mut 0) }.into();
            }
            if boot::crash_update(&input).kind == model::EffectKind::Cancel as u8 {
                app.input.borrow_mut().reset();
                app.navigation.queue(Transition::Pop);
            }
        }
    }

    #[inline(never)]
    pub(super) fn render(&self, app: &App) -> bool {
        if let Self::Crash(slot) = self {
            // Keep the 19 commands and wrapped labels out of the header's stack.
            let Some(mut report) = Report::allocate() else {
                xp_boot_failed()
            };
            if !report.draw(app, slot.get().cast()) {
                xp_boot_failed()
            }
        }
        true
    }
}

pub(super) fn layout(app: &App, kind: u8) -> view::Layout {
    let mut layout = screen_layout();
    unsafe {
        layout.line_height = app.resources.line_height(layout.title_font) as i16;
    }
    layout.view = kind;
    layout.refresh = Refresh::Fast as u8;
    layout
}

#[repr(C)]
#[derive(Default)]
struct Labels {
    panic: *const u8,
    text: [*const u8; 16],
}

const REPORT_LINES: usize = 15;

struct Report {
    commands: [Command; 19],
    lines: [Text; REPORT_LINES],
    labels: Labels,
}

impl Report {
    #[inline(always)]
    fn allocate() -> Option<alloc::boxed::Box<Self>> {
        unsafe {
            stable_owner::allocate::<Report>(|p| {
                // Construct each Vec in place. An array temporary would keep
                // 180 extra bytes live through the SD font lookup in the header.
                let lines = ptr::addr_of_mut!((*p).lines).cast::<Text>();
                for i in 0..REPORT_LINES {
                    lines.add(i).write(Text::default());
                }
                ptr::addr_of_mut!((*p).labels).write(Labels::default());
                ptr::addr_of_mut!((*p).commands).write_bytes(0, 1);
            })
        }
    }

    fn prepare(&mut self, app: &App, reason: *const u8) -> Option<view::Layout> {
        let mut l = layout(app, view::CRASH);
        let fit = Fit {
            services: Measure::Resources(app.resources),
            font: l.title_font,
            bold: false,
            width: i32::from(l.screen.w) - 2 * i32::from(l.side_padding),
        };
        let description =
            unsafe { app.resources.translate(STR_CRASH_DESCRIPTION).bytes() }.unwrap_or_default();
        self.labels.panic = reason;
        self.labels.text[0] = unsafe { app.resources.translate(STR_CRASH_REASON).data };
        let Ok(count) = fit.wrap(description, &mut self.lines[..10]) else {
            return None;
        };
        l.description_lines = count as u8;
        let Ok(count) = fit.wrap(
            unsafe { CStr::from_ptr(reason.cast()) }.to_bytes(),
            &mut self.lines[10..],
        ) else {
            return None;
        };
        l.panic_lines = count as u8;
        for (label, line) in self.labels.text[1..].iter_mut().zip(&self.lines) {
            *label = line.wire().data;
        }
        Some(l)
    }

    fn draw(&mut self, app: &App, slot: *mut c_void) -> bool {
        // The HAL lends the captured RTC message until reset. Translations are static.
        let mut reason = xp_boot_panic();
        if unsafe { *reason } == 0 {
            reason = unsafe { app.resources.translate(STR_CRASH_NO_REASON).data };
        }
        let Some(l) = self.prepare(app, reason) else {
            return false;
        };
        present(
            app,
            SimpleScreen::Crash,
            l,
            &mut self.commands,
            &self.labels,
            slot,
        );
        true
    }
}

unsafe fn text(labels: &Labels, h: u32) -> abi::Text {
    let i = match h {
        view::VERSION..=view::SUBTITLE => h - view::VERSION,
        view::REASON => 0,
        16..=25 => h - view::DESCRIPTION + 1,
        32..=36 => h - view::PANIC + 11,
        _ => return abi::Text::from_terminated(b"\0"),
    };
    abi::Text::from_terminated(CStr::from_ptr(labels.text[i as usize].cast()).to_bytes_with_nul())
}

#[inline(never)]
fn present(
    app: &App,
    screen: SimpleScreen,
    l: view::Layout,
    commands: &mut [Command],
    labels: &Labels,
    slot: *mut c_void,
) {
    let Some(scene) = build(app, l, commands, labels) else {
        return;
    };
    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(any(feature = "simple-band-compare", feature = "app-test"))
    ))]
    unsafe {
        if matches!(screen, SimpleScreen::Splash) {
            splash::boot(app, &scene, labels);
        } else {
            replay::crash(&scene, labels, slot);
        }
    }
    #[cfg(not(all(
        feature = "display-uc8253",
        target_os = "none",
        not(any(feature = "simple-band-compare", feature = "app-test"))
    )))]
    buffered(app, screen, &scene, labels, slot);
}

#[cfg(not(all(
    feature = "display-uc8253",
    target_os = "none",
    not(any(feature = "simple-band-compare", feature = "app-test"))
)))]
fn buffered(
    app: &App,
    screen: SimpleScreen,
    scene: &xp_ui::scene::Scene<'_>,
    labels: &Labels,
    slot: *mut c_void,
) {
    let paint = labels.paint();
    // Preparation and both uploads are synchronous. No scene pointer survives drop.
    unsafe {
        let painted = scene::present_with_owner(
            app.resources,
            screen,
            ptr::null(),
            scene,
            &paint,
            Refresh::Fast,
            slot,
        );
        if painted.is_some() {
            (app.resources.refresh)(Refresh::Fast as u8);
        } else if cfg!(all(
            feature = "band-only",
            not(feature = "simple-band-compare")
        )) {
            xp_boot_failed()
        }
    }
}

unsafe extern "C" fn valid(_: *mut c_void, h: u32, generation: u32) -> u8 {
    (generation == 1
        && matches!(
            h,
            view::LOGO | view::HEADER | view::HINTS | view::VERSION..=view::REASON | 16..=25 | 32..=36
        )) as u8
}

#[cfg(not(all(
    feature = "display-uc8253",
    target_os = "none",
    not(any(feature = "simple-band-compare", feature = "app-test"))
)))]
unsafe extern "C" fn resource(
    _ctx: *mut c_void,
    _: *const xp_core::glyph::GlyphTarget,
    _cmd: *const Command,
    _clip: xp_ui::scene::Rect,
) {
    #[cfg(any(not(feature = "band-only"), feature = "simple-band-compare"))]
    {
        let services = super::app().unwrap().resources;
        let c = &*_cmd;
        match c.resource {
            view::LOGO => (services.icon_draw)(7, c.rect),
            #[cfg(feature = "band-only")]
            view::HEADER | view::HINTS => {} // The comparison loan owns both.
            #[cfg(not(feature = "band-only"))]
            view::HEADER => super::header::home(c.rect, Some(services.translate(STR_CRASH_TITLE))),
            #[cfg(not(feature = "band-only"))]
            view::HINTS => {
                let blank = abi::Text::from_terminated(b"\0");
                super::hints::paint(
                    services,
                    &[services.translate(STR_BACK), blank, blank, blank],
                    Some(_clip),
                );
            }
            h => services.draw_text(c, _clip, text(&*_ctx.cast(), h)),
        }
    }
}

fn splash_labels(app: &App) -> Labels {
    let mut labels = Labels::default();
    // SAFETY: both native pointers refer to firmware string literals.
    unsafe {
        labels.text[0] = XP_BOOT_VERSION;
        labels.text[1] = XP_BOOT_PRODUCT;
        labels.text[2] = app.resources.translate(STR_BOOTING).data;
    }
    labels
}

fn build<'a>(
    app: &App,
    l: view::Layout,
    commands: &'a mut [Command],
    labels: &Labels,
) -> Option<xp_ui::scene::Scene<'a>> {
    let mut arena = Arena::new(commands, &mut [], &mut []).ok()?;
    view::view(&mut arena, &l, &mut |h, f, s| unsafe {
        app.resources.text_width(text(labels, h), f, s)
    })
    .ok()?;
    arena.finish(Refresh::Fast, 1).ok()
}

#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "app-test")
))]
pub(super) mod splash;

#[cfg(not(all(
    feature = "display-uc8253",
    target_os = "none",
    not(any(feature = "simple-band-compare", feature = "app-test"))
)))]
impl Labels {
    fn paint(&self) -> Paint {
        Paint {
            context: ptr::from_ref(self).cast_mut().cast(),
            clear: None,
            text: None,
            resource_valid: Some(valid),
            resource: Some(resource),
        }
    }
}

#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "app-test")
))]
pub(super) mod replay;
