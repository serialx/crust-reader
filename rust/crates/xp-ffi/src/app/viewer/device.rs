//! Loop input, presentation and teardown serialize on the App render token.
//! Rows and popup callbacks borrow a separate receipt, never the live visit.
use super::{
    cover::{Cover, Error, Output},
    *,
};
use crate::{
    app::{
        self as application,
        epub::display::{Kind, Op, Physical, Query},
        files::device::Card,
        ActivityResult, Owner,
    },
    page_render::images::{self, ViewerOutput, ViewerSize as Size},
};
use core::{
    cell::UnsafeCell,
    ffi::{c_void, CStr},
    mem::MaybeUninit,
    ptr,
};
use xp_core::i18n::ids::*;
use xp_ui::app::Services;
use xp_ui::scene::{Rect, Refresh};
#[cfg(all(feature = "display-uc8253", target_os = "none"))]
mod bands;
#[cfg(all(feature = "display-uc8253", target_os = "none"))]
mod composed;
#[cfg(all(feature = "display-uc8253", target_os = "none"))]
mod passes;
#[cfg(all(feature = "display-uc8253", target_os = "none"))]
mod rows;
#[cfg(all(feature = "display-uc8253", target_os = "none"))]
mod panel {
    use super::{physical::GlyphTarget, *};
    use crate::app::epub::band_geometry::BandGeometry;
    pub(super) use crate::display_source::{DisplayPlaneSource, DisplaySource};
    extern "C" {
        fn freeink_x3_abandon_band();
    }
    pub(super) fn width() -> i32 {
        BandGeometry::current().width as i32
    }
    pub(super) fn height() -> i32 {
        BandGeometry::current().height as i32
    }
    pub(super) fn first() -> u16 {
        BandGeometry::current().first() as u16
    }
    pub(super) fn first_rows() -> u16 {
        BandGeometry::current().first_rows() as u16
    }
    pub(super) fn x4() -> bool {
        width() == 800
    }
    pub(super) fn inverted() -> bool {
        app().epub.query(Query::Inverted) != 0
    }
    pub(super) unsafe fn install(source: *mut DisplaySource) -> bool {
        (app().epub.display_source)(source) != 0
    }
    pub(super) unsafe fn detach() {
        (app().epub.display_source)(ptr::null_mut());
    }
    pub(super) unsafe fn abandon() {
        freeink_x3_abandon_band()
    }
    pub(super) unsafe fn raster(page: Raw, target: &GlyphTarget, pass: u8) -> bool {
        (io().paint.unwrap())(page, target, pass)
    }
}
#[cfg(all(feature = "display-uc8253", target_os = "none"))]
use crate::app::scene::list;
#[cfg(all(feature = "display-uc8253", target_os = "none"))]
mod physical {
    use super::*;
    pub(super) use xp_core::glyph::GlyphTarget;
    pub(super) unsafe fn allocate(bytes: usize) -> *mut u8 {
        (app().resources.buffer_allocate)(abi::MEMORY_DEFAULT, bytes)
    }
    pub(super) unsafe fn free(data: *mut u8) {
        (app().resources.buffer_release)(abi::MEMORY_DEFAULT, data)
    }
    pub(super) fn stride() -> usize {
        application::epub::band_geometry::BandGeometry::current().stride
    }
    pub(super) unsafe fn target() -> GlyphTarget {
        let mut page = MaybeUninit::uninit();
        crate::page_render::direct::xp_native_render_target(page.as_mut_ptr());
        page.assume_init().glyphs
    }
    pub(super) unsafe fn raster(page: Raw, target: &GlyphTarget) -> bool {
        (io().paint.unwrap())(page, target, 0)
    }
    pub(super) unsafe fn release(page: Raw) {
        (io().release.unwrap())(page)
    }
}
#[cfg(not(feature = "band-only"))]
mod buffered;
mod diagnostic;
type Raw = *mut c_void;
type Result<T> = core::result::Result<T, Error>;
type Write = unsafe extern "C" fn(Raw, u32, *const u8, usize) -> bool;
#[repr(C)]
struct Leaves {
    overlay: unsafe extern "C" fn() -> bool,
    held: unsafe extern "C" fn() -> bool,
    custom: unsafe extern "C" fn(),
    copy: unsafe extern "C" fn(*const u8, *const u8, *const u8, *mut bool) -> bool,
    begin: unsafe extern "C" fn() -> bool,
    publish: unsafe extern "C" fn(&Size, *mut bool, *mut bool) -> bool,
    cleanup: unsafe extern "C" fn(bool),
    fit: unsafe extern "C" fn(&mut Size, bool),
    open: unsafe extern "C" fn(Raw, *const u8, &mut Size, bool) -> u8,
    close: unsafe extern "C" fn(Raw),
    rewind: unsafe extern "C" fn(Raw) -> bool,
    draw: Option<unsafe extern "C" fn(Raw, &Size) -> bool>,
    pack: Option<unsafe extern "C" fn(Raw, &Size, bool, *mut bool) -> Raw>,
    write: Option<Write>,
    generation: Option<unsafe extern "C" fn(Raw) -> u32>,
    release: Option<unsafe extern "C" fn(Raw)>,
    paint: Option<unsafe extern "C" fn(Raw, &xp_core::glyph::GlyphTarget, u8) -> bool>,
}
extern "C" {
    static XP_VIEWER_PHYSICAL: Leaves;
}
fn io() -> &'static Leaves {
    unsafe { &XP_VIEWER_PHYSICAL }
}
fn app() -> &'static App {
    application::app().unwrap_or_else(|| unsafe { crate::abort() })
}
fn overlay() -> bool {
    unsafe { (io().overlay)() }
}
fn resident() -> bool {
    #[cfg(all(feature = "display-uc8253", target_os = "none"))]
    return app().epub.query(Query::UsesBandPath) != 0;
    #[cfg(not(all(feature = "display-uc8253", target_os = "none")))]
    false
}
fn release() {
    unsafe { app().epub.font_release(app().resources.font_owner) }
}
fn tr(id: u16) -> abi::Text {
    unsafe { app().resources.translate(id) }
}
fn operation(kind: Kind, mode: u8, value: u32) -> bool {
    let mut op = Op::new(kind);
    op.mode = mode;
    op.value = value;
    app().epub.operation(&op) != 0
}
fn refresh(mode: Refresh) {
    unsafe { (app().resources.refresh)(mode as u8) }
}
fn error(shortage: bool) -> Error {
    if shortage {
        Error::Shortage
    } else {
        Error::Io
    }
}

#[repr(align(8))]
struct Bitmap([MaybeUninit<usize>; 104]);
impl Bitmap {
    fn raw(&mut self) -> Raw {
        self.0.as_mut_ptr().cast()
    }
    unsafe fn open(&mut self, path: &[u8], size: &mut Size, dither: bool) -> u8 {
        let status = (io().open)(self.raw(), path.as_ptr(), size, dither);
        if status == 0 {
            let screen = application::startup::layout(app(), 5).screen;
            let pos = boot::placement(
                size.width,
                size.height,
                screen.w.into(),
                screen.h.into(),
                false,
            );
            size.x = pos.x;
            size.y = pos.y;
        }
        status
    }
}
impl Drop for Bitmap {
    fn drop(&mut self) {
        unsafe { (io().close)(self.raw()) }
    }
}
fn size() -> Size {
    Size {
        absolute: app().epub.query(Query::AbsoluteSupported) != 0,
        ..Default::default()
    }
}
fn bmp(path: &[u8]) -> bool {
    path.last_chunk::<4>()
        .is_some_and(|s| s.eq_ignore_ascii_case(b".bmp"))
}
fn probe(path: &[u8], cover: bool) -> Result<Size> {
    let mut size = size();
    unsafe {
        images::viewer(path, &mut size, ViewerOutput::Probe).map_err(error)?;
        (io().fit)(&mut size, cover);
    }
    Ok(size)
}

struct Writer;
impl Output for Writer {
    fn copy(&mut self, path: &[u8], dest: &CStr, temporary: &CStr) -> Result<()> {
        let mut shortage = false;
        unsafe {
            (io().copy)(
                path.as_ptr(),
                dest.as_ptr().cast(),
                temporary.as_ptr().cast(),
                &mut shortage,
            )
        }
        .then_some(())
        .ok_or(error(shortage))
    }
    fn convert(&mut self, path: &[u8]) -> Result<()> {
        if !unsafe { (io().begin)() } {
            return Err(Error::Io);
        }
        let mut keep = false;
        let result = (|| unsafe {
            let mut size = probe(path, true)?;
            if !resident() {
                operation(Kind::Clear, 0, 255);
            }
            images::viewer(path, &mut size, ViewerOutput::Cover(resident())).map_err(error)?;
            let mut shortage = false;
            (io().publish)(&size, &mut shortage, &mut keep)
                .then_some(())
                .ok_or(error(shortage))
        })();
        unsafe { (io().cleanup)(keep) };
        result
    }
    fn release_fonts(&mut self) {
        release()
    }
    fn invalidate(&mut self, dest: &CStr) {
        (&Card::default()).sleep_image_changed(dest.to_bytes())
    }
    fn custom_mode(&mut self) {
        unsafe { (io().custom)() }
    }
    fn save_settings(&mut self) {
        crate::settings::save::save();
    }
}

struct Screen {
    visit: UnsafeCell<Visit>,
    #[cfg(all(feature = "display-uc8253", target_os = "none"))]
    record: UnsafeCell<bands::Record>,
}
pub(in crate::app) fn create(path: &[u8]) -> Option<Owner> {
    Visit::admit(path, resident(), release, |name| unsafe {
        Owner::session(|out: *mut Screen| {
            Visit::init((&raw mut (*out).visit).cast(), name);
            #[cfg(all(feature = "display-uc8253", target_os = "none"))]
            bands::Record::init((&raw mut (*out).record).cast());
        })
    })
}
impl Screen {
    fn log(&self, what: &[u8]) {
        unsafe {
            if (app().epub.log_enabled)(0) != 0 {
                (app().epub.log)(
                    0,
                    abi::Text::from_bytes(b"ACT"),
                    abi::Text::from_bytes(what),
                )
            }
        }
    }
    fn show(&self, v: &mut Visit) {
        v.enter(&&Card::default(), overlay());
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        if resident() {
            return self.paint(v, None);
        }
        #[cfg(not(feature = "band-only"))]
        buffered::show(v)
    }
    fn reenter(&self) {
        let _token = app().render_lock();
        self.log(b"Entering activity: BmpViewer");
        self.show(unsafe { &mut *self.visit.get() });
    }
    fn save(&self, selection: u8) {
        let _token = app().render_lock();
        let v = unsafe { &mut *self.visit.get() };
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        if resident() {
            return self.save_bands(v, selection);
        }
        #[cfg(not(feature = "band-only"))]
        unsafe {
            app().resources.popup_draw(tr(STR_LOADING_POPUP));
            let Some(cover) = Cover::for_image(v.path.bytes(), overlay()) else {
                return;
            };
            let saved = cover.write(v.path.bytes(), false, &mut Writer).is_ok();
            app()
                .resources
                .popup_draw(tr(if saved { STR_DONE } else { STR_FAILED_LOWER }));
            (app().runtime.delay_ms)(1000);
            self.show(v);
        }
    }
}
impl application::Session for Screen {
    fn facts(&self) -> abi::LegacyFacts {
        abi::LegacyFacts {
            kind: abi::BITMAP,
            ..unsafe { core::mem::zeroed() }
        }
    }
    fn enter(&self, _: &App) {
        self.reenter()
    }
    fn input(&self, app: &App, input: Input) {
        let token = app.render_lock();
        let v = unsafe { &mut *self.visit.get() };
        match v
            .model
            .input(&input, resident(), || unsafe { (io().held)() })
        {
            Action::Stay => {}
            Action::Back => {
                let path = v.path.wire();
                drop(token);
                app.navigate(abi::Launch::new(
                    abi::FILES,
                    abi::LaunchPayload::Files(path),
                ));
            }
            Action::Repaint => {
                drop(token);
                app.request(false);
            }
            Action::Reload => self.show(v),
            Action::Sibling { restore_on_failure } => {
                #[cfg(all(feature = "display-uc8253", target_os = "none"))]
                if resident() {
                    return self.select(v, restore_on_failure);
                }
                #[cfg(not(feature = "band-only"))]
                v.sibling(
                    false,
                    overlay(),
                    |v, _| {
                        self.show(v);
                        true
                    },
                    |_| {},
                );
            }
            Action::Confirm => {
                let result = confirm(app, v.path.bytes(), || {
                    #[cfg(all(feature = "display-uc8253", target_os = "none"))]
                    unsafe {
                        (*self.record.get()).selection = u8::MAX;
                        (*self.record.get()).loading = false;
                    }
                });
                drop(token);
                if result == Confirmation::Rejected {
                    self.reenter();
                    app.request(false);
                }
            }
            Action::Save => {
                drop(token);
                self.save_retry();
            }
        }
    }
    fn render(&self, _: &mut abi::RenderToken) -> bool {
        let v = unsafe { &mut *self.visit.get() };
        if v.model.gate.failed() {
            #[cfg(all(feature = "display-uc8253", target_os = "none"))]
            if resident() {
                return self.retry_error(v);
            }
            #[cfg(not(feature = "band-only"))]
            buffered::show(v);
        }
        !v.model.gate.failed()
    }
    fn exit(&self) {
        self.log(b"Exiting activity: BmpViewer");
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        if resident() {
            return self.leave();
        }
        #[cfg(not(feature = "band-only"))]
        {
            operation(Kind::Clear, 0, 255);
            refresh(Refresh::Half);
        }
    }
    fn take_result(&self) -> ActivityResult {
        ActivityResult::Closed
    }
    fn returned(&self, _: &App, result: ActivityResult) {
        match result {
            ActivityResult::Dialog(Some(dialog::Result::Confirmed(selection))) => {
                self.save(selection)
            }
            _ => self.reenter(),
        }
    }
    fn failed_push(&self) {}
}
impl Screen {
    fn save_retry(&self) {
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        self.save(unsafe { (*self.record.get()).selection })
    }
}

#[cfg(all(feature = "serial-control", not(feature = "app-test")))]
impl crate::app::ControlScreen for Screen {
    fn control_screen(&self) -> crate::app::session_name::Screen {
        crate::app::session_name::Screen::Image
    }
}
