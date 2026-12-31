//! The incoming activity owns the detached rows. Only the render-locked
//! transition and synchronous teardown visitors can borrow the entry.
use super::sleep::{Boot, Entry, Standby};
use crate::app::{
    self,
    epub::display::{Kind, Op, Physical, Query},
    sleep_art as art, startup, App, Owner, RenderGuard,
};
use art::Storage;
use core::{
    cell::UnsafeCell,
    ffi::{c_void, CStr},
    ptr::NonNull,
};
use xp_ui::boot::sleep::{self, Host, Recipe, Rows};
use xp_ui::{
    boot::view,
    scene::{Command, Refresh},
};

#[cfg(feature = "display-uc8253")]
mod bands;
#[cfg(not(all(feature = "band-only", crust_shipping)))]
mod buffered;
mod card;
mod rows;

type Raw = *mut c_void;
type Previous = Rows<rows::Detached>;
const FRAME: &CStr = c"/.crosspoint/sleep_frame.bin";
#[repr(C)]
#[derive(Default)]
struct Facts {
    mode: u8,
    quick: u8,
    reader: u8,
    crop: u8,
    filter: u8,
    orientation: u8,
    reader_orientation: u8,
    direct: bool,
    ssd: bool,
    ultra: bool,
    metalio: bool,
    width: i16,
    height: i16,
}
extern "C" {
    fn xp_native_sleep_facts(out: *mut Facts);
    fn xp_native_sleep_bezel(bottom: *mut i16, left: *mut i16, radius: *mut u8);
    fn xp_native_sleep_orientation(value: u8);
    fn xp_native_sleep_normalize();
    fn xp_native_sleep_vcom();
    fn xp_native_sleep_log(enter: bool);
    #[cfg(all(feature = "serial-control", feature = "display-uc8253"))]
    fn xp_native_sleep_result(fallback: bool, page: bool);
    fn xp_native_sleep_left_out(path: *const core::ffi::c_char, why: u8);
    fn xp_native_sleep_product() -> *const core::ffi::c_char;
    fn xp_native_sleep_gray_base(direct: bool) -> bool;
}
fn facts() -> Facts {
    let mut f = Facts::default();
    unsafe { xp_native_sleep_facts(&mut f) }
    f
}
#[cfg(feature = "display-uc8253")]
fn geometry() -> app::epub::band_geometry::BandGeometry {
    app::epub::band_geometry::BandGeometry::current()
}

pub(in crate::app) struct Screen {
    timeout: bool,
    entry: UnsafeCell<Entry<rows::Detached>>,
}

pub(in crate::app) fn create(timeout: bool) -> Option<Owner> {
    let screen = unsafe {
        app::stable_owner::allocate::<Screen>(|p| {
            p.write(Screen {
                timeout,
                entry: UnsafeCell::new(Entry::new()),
            })
        })?
    };
    Some(Owner::Sleep(screen.into()))
}
pub(in crate::app) fn exit() {
    unsafe { xp_native_sleep_log(false) }
}
impl Screen {
    pub(in crate::app) fn freeze(&self, app: &App) {
        unsafe { (*self.entry.get()).freeze(&Device { app, screen: self }) }
    }
    #[inline(never)]
    pub(in crate::app) fn enter(&self, app: &App) {
        unsafe {
            xp_native_sleep_log(true);
            (*self.entry.get()).enter(&Device { app, screen: self })
        }
    }
}

struct Device<'a> {
    app: &'a App,
    screen: &'a Screen,
}
#[derive(Default)]
struct Scratch {
    why: art::Reason,
    said: bool,
}
impl art::Scratch for Scratch {
    fn admit(&mut self, _: usize) -> art::Paint {
        Ok(())
    }
    fn because(&mut self, why: art::Reason) {
        self.why = why;
    }
    #[inline(never)]
    fn left_out(&mut self, path: Option<&CStr>) {
        let why = core::mem::take(&mut self.why);
        let path = match path {
            Some(_) if why == art::Reason::Missing => return,
            None if self.said => return,
            path => path.map_or(core::ptr::null(), CStr::as_ptr),
        };
        self.said = true;
        unsafe { xp_native_sleep_left_out(path, why as u8) }
    }
}
impl Device<'_> {
    fn label(&self, id: u32) -> app::abi::Text {
        unsafe {
            match id {
                view::TITLE => app::abi::Text::from_terminated(
                    CStr::from_ptr(xp_native_sleep_product()).to_bytes_with_nul(),
                ),
                view::SUBTITLE => self
                    .app
                    .resources
                    .translate(xp_core::i18n::ids::STR_SLEEPING),
                _ => self
                    .app
                    .resources
                    .translate(xp_core::i18n::ids::STR_ENTERING_SLEEP),
            }
        }
    }
    fn width(&self, h: u32, f: i32, s: u8) -> i32 {
        unsafe { self.app.resources.text_width(self.label(h), f, s) }
    }
    fn moon_command(&self) -> Option<Command> {
        let (mut bottom, mut left, mut radius) = (0, 0, 0);
        let layout = startup::layout(self.app, 3);
        unsafe { xp_native_sleep_bezel(&mut bottom, &mut left, &mut radius) }
        let mut commands = [Command::default()];
        Boot::Moon {
            bottom,
            left,
            radius,
        }
        .build(layout, &mut commands, |_, _, _| -1)?;
        Some(commands[0])
    }
    fn physical(&self, kind: Kind, mode: u8, value: u32) -> u32 {
        let mut op = Op::new(kind);
        op.mode = mode;
        op.value = value;
        self.app.epub.operation(&op)
    }
    fn picture(&self) -> (art::Screen, art::Panel) {
        let f = facts();
        (
            art::Screen {
                width: f.width.into(),
                height: f.height.into(),
                crop: f.crop == 1,
                filter: match f.filter {
                    0 => art::Filter::None,
                    2 => art::Filter::Inverted,
                    _ => art::Filter::Mono,
                },
            },
            art::Panel {
                ssd: f.ssd,
                ultra_x4: f.ultra,
                inverted: self.app.epub.query(Query::Inverted) != 0,
                absolute: self.app.epub.query(Query::AbsoluteSupported) != 0,
                direct: f.direct,
            },
        )
    }
}
impl Host for Device<'_> {
    type Recipe = rows::Detached;
    type File = card::File;
    type ReaderPage = ();
    type Guard = RenderGuard;
    type Orientation = u8;
    #[cfg(feature = "display-uc8253")]
    type Standby = Standby<bands::Installed<bands::Scene>, bands::Parked>;
    #[cfg(feature = "display-uc8253")]
    type Installed<'a>
        = bands::Installed<bands::Scene>
    where
        Self: 'a;
    #[cfg(feature = "display-uc8253")]
    type Moon<'a>
        = bands::Installed<bands::Moon>
    where
        Self: 'a;
    #[cfg(not(feature = "display-uc8253"))]
    type Standby = ();
    #[cfg(not(feature = "display-uc8253"))]
    type Installed<'a>
        = ()
    where
        Self: 'a;
    #[cfg(not(feature = "display-uc8253"))]
    type Moon<'a>
        = buffered::NoMoon
    where
        Self: 'a;
    fn panel(&self) -> sleep::Panel {
        sleep::Panel {
            stride: self.app.epub.query(Query::WidthBytes) as usize,
            height: self.app.epub.query(Query::Height) as usize,
            band_rows: 80,
            x3: self.app.epub.query(Query::IsX3) != 0,
            metalio: facts().metalio,
        }
    }
    // Stack audit: replay.py names this function as a display source. Inlined into a sleep picture, the audit loses the route behind it.
    #[inline(never)]
    fn transfer(&self, kind: sleep::Transfer) {
        let mode = match kind {
            sleep::Transfer::Fast => Refresh::Fast,
            sleep::Transfer::Half => Refresh::Half,
            sleep::Transfer::Full => Refresh::Full,
            sleep::Transfer::GrayBaseFast => {
                self.physical(Kind::GrayBase, Refresh::Fast as u8, 0);
                return;
            }
        };
        unsafe { (self.app.resources.refresh)(mode as u8) }
    }
    fn open_frame(&self) -> Option<Self::File> {
        card::Card(self.app).create(FRAME)
    }
    fn banded(&self) -> bool {
        #[cfg(feature = "display-uc8253")]
        return self.app.epub.query(Query::UsesBandPath) != 0;
        #[cfg(not(feature = "display-uc8253"))]
        false
    }
    // Keep the sleep entry frame at its audited size.
    #[inline(never)]
    fn inputs(&self) -> sleep::Inputs {
        let f = facts();
        sleep::Inputs {
            mode: f.mode,
            timeout: self.screen.timeout,
            quick_after_timeout: f.quick == 1,
            reader: f.reader != 0,
            inverted: self.app.epub.query(Query::Inverted) != 0,
        }
    }
    fn capture_for_sleep(&self, kind: sleep::Capture) -> Option<Previous> {
        rows::capture(kind)
    }
    fn publish(&self, _: &Previous) {
        rows::publish(self.screen.entry.get().cast())
    }
    fn take_reader_page(&self) -> Option<()> {
        #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
        unsafe {
            app::epub::end_sleep_page()
        }
        None
    }
    fn try_lock(&self) -> Option<RenderGuard> {
        let runtime = self.app.runtime;
        let token = unsafe { (runtime.render_try_lock)() };
        if token.is_null() {
            return None;
        }
        Some(RenderGuard { token, runtime })
    }
    fn displayed(&self) -> Option<sleep::Source> {
        rows::displayed()
    }
    fn published_source(&self, _: &Previous) -> sleep::Source {
        rows::identity(self.screen.entry.get().cast())
    }
    fn unpublish(&self, _: &Previous) {
        rows::unpublish(self.screen.entry.get().cast())
    }
    fn normalize(&self) {
        unsafe { xp_native_sleep_normalize() }
    }
    fn orientation(&self) -> u8 {
        facts().orientation
    }
    fn restore(&self, o: u8) {
        unsafe { xp_native_sleep_orientation(o) }
    }
    fn portrait(&self) {
        self.restore(0)
    }
    fn was_reading(&self) -> bool {
        facts().reader != 0
    }
    fn reader_orientation(&self) {
        unsafe { (self.app.epub.render_orientation)(facts().reader_orientation) }
    }
    fn refresh_vcom_if_usb(&self) {
        unsafe { xp_native_sleep_vcom() }
    }
    fn release_fonts(&self) {
        unsafe { self.app.epub.font_release(self.app.resources.font_owner) }
    }
    fn reserve(&self, _standby: &mut Self::Standby, _dark: bool) -> bool {
        #[cfg(feature = "display-uc8253")]
        return _standby.reserve(
            startup::layout(self.app, 1),
            _dark,
            |h, f, s| self.width(h, f, s),
            |commands, dark| bands::reserve(self, commands, dark),
        );
        #[cfg(not(feature = "display-uc8253"))]
        false
    }
    fn swap_reserved(&self, _standby: &mut Self::Standby) {
        #[cfg(feature = "display-uc8253")]
        _standby.swap();
        #[cfg(all(feature = "serial-control", feature = "display-uc8253"))]
        unsafe {
            xp_native_sleep_result(true, false);
        }
    }
    fn message<'a>(
        &'a self,
        _rows: &'a mut Previous,
        _invert: bool,
    ) -> Option<Self::Installed<'a>> {
        #[cfg(feature = "display-uc8253")]
        return bands::message(self, _rows, _invert);
        #[cfg(not(feature = "display-uc8253"))]
        None
    }
    fn moon<'a>(&'a self, _rows: &'a mut Previous) -> Option<Self::Moon<'a>> {
        #[cfg(feature = "display-uc8253")]
        return bands::moon(self, _rows);
        #[cfg(not(feature = "display-uc8253"))]
        None
    }
    fn frame_exists(&self) -> bool {
        card::Card(self.app).exists(FRAME)
    }
    fn remove_frame(&self) {
        card::Card(self.app).remove(FRAME)
    }
    fn blank(&self) -> Option<Self::Installed<'_>> {
        let mut commands = [Command::default()];
        Boot::Blank.build(startup::layout(self.app, 2), &mut commands, |_, _, _| -1)?;
        #[cfg(feature = "display-uc8253")]
        if self.banded() {
            return bands::blank(self, &commands);
        }
        #[cfg(not(all(feature = "band-only", crust_shipping)))]
        self.physical(Kind::Clear, 0, 255);
        #[cfg(feature = "display-uc8253")]
        return Some(bands::Installed::buffered());
        #[cfg(not(feature = "display-uc8253"))]
        Some(())
    }
    fn invert_frame(&self) {
        #[cfg(not(all(feature = "band-only", crust_shipping)))]
        buffered::invert();
    }
    fn buffered_popup(&self, _preserve: bool) {
        #[cfg(not(all(feature = "band-only", crust_shipping)))]
        buffered::popup(_preserve);
    }
    fn buffered_moon(&self) -> bool {
        #[cfg(not(all(feature = "band-only", crust_shipping)))]
        return buffered::boot(self, true);
        #[cfg(all(feature = "band-only", crust_shipping))]
        false
    }
    fn buffered_default(&self) -> bool {
        #[cfg(not(all(feature = "band-only", crust_shipping)))]
        return buffered::boot(self, false);
        #[cfg(all(feature = "band-only", crust_shipping))]
        false
    }
    fn custom(&self) -> bool {
        let (screen, panel) = self.picture();
        #[cfg(feature = "display-uc8253")]
        if self.banded() {
            return bands::artwork(self, None).draw(screen, &panel).wallpaper();
        }
        #[cfg(not(all(feature = "band-only", crust_shipping)))]
        return buffered::wallpaper(self, screen, &panel);
        #[cfg(all(feature = "band-only", crust_shipping))]
        false
    }
    fn cover(&self, overlay: bool, background: Option<&mut Previous>) -> sleep::Cover {
        let (screen, panel) = self.picture();
        let Some(path) = card::lookup(self.app, screen, &panel) else {
            return sleep::Cover::Unavailable;
        };
        let path = unsafe { CStr::from_ptr(path.wire().data.cast()) };
        #[cfg(feature = "display-uc8253")]
        if self.banded() {
            return result(
                bands::artwork(self, background)
                    .draw(screen, &panel)
                    .draw_cover(path, overlay),
            );
        }
        #[cfg(not(all(feature = "band-only", crust_shipping)))]
        return result(buffered::cover(self, screen, &panel, path, overlay));
        #[cfg(all(feature = "band-only", crust_shipping))]
        sleep::Cover::Unavailable
    }
    fn overlay(
        &self,
        background: Option<&mut Previous>,
        invert: bool,
        _standby: Option<&mut Self::Standby>,
    ) -> bool {
        let (screen, panel) = self.picture();
        #[cfg(feature = "display-uc8253")]
        if self.banded() {
            // The message can discard a failed recipe after a successful capture.
            #[cfg(feature = "serial-control")]
            let page = matches!(background.as_deref(), Some(rows) if !matches!(rows, Rows::Empty));
            let mut art = bands::artwork(self, background);
            let shown = if facts().mode == 7 {
                art.overlay(
                    screen,
                    &panel,
                    invert,
                    _standby.and_then(Standby::parked_frame),
                )
            } else {
                art.draw(screen, &panel).page_overlay(invert)
            };
            #[cfg(feature = "serial-control")]
            if shown {
                unsafe { xp_native_sleep_result(false, page) };
            }
            return shown;
        }
        #[cfg(not(all(feature = "band-only", crust_shipping)))]
        return buffered::overlay(self, screen, &panel);
        #[cfg(all(feature = "band-only", crust_shipping))]
        false
    }
}
fn result(cover: art::Cover) -> sleep::Cover {
    match cover {
        art::Cover::Unavailable => sleep::Cover::Unavailable,
        art::Cover::Shown => sleep::Cover::Shown,
        art::Cover::Default => sleep::Cover::Default,
    }
}
impl Device<'_> {
    fn base(&self, mode: art::Base) -> bool {
        if mode == art::Base::Half {
            self.physical(Kind::GrayBase, Refresh::Half as u8, 0);
            true
        } else {
            unsafe { xp_native_sleep_gray_base(mode == art::Base::Direct) }
        }
    }
    fn copy(&self, plane: art::Plane) {
        self.physical(
            if plane == art::Plane::Lsb {
                Kind::CopyLsb
            } else {
                Kind::CopyMsb
            },
            0,
            0,
        );
    }
}
