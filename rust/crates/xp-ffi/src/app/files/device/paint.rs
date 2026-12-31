use super::*;
#[cfg(all(feature = "display-uc8253", crust_shipping))]
use crate::app::epub::children::{
    displayed::{self, Labels, Live, Rebuild, Rows as Displayed},
    list_navigation,
};
use crate::app::{
    epub::option_popup,
    scene,
    text_fit::{Fit, Measure},
};
use core::{cell::Cell, ffi::CStr};
use file_view::*;
use presentation::{Metrics, View};
use row_presenter::{Cuts, Lock, Surface};
use xp_core::i18n::ids::*;
#[cfg(not(feature = "band-only"))]
use xp_ui::ffi::{Paint, SceneView};
use xp_ui::{
    reader_chrome::runtime::ThemeMode,
    scene::{Error, Refresh},
};

pub(in crate::app) struct Display {
    slot: UnsafeCell<Backing>,
    serial: Cell<u32>,
    visit: Cell<*mut Visit>,
    scratch: UnsafeCell<[u8; 512]>,
    // Only the render task writes the unpublished layout and cuts. They
    // cannot share storage with the input task's last published geometry.
    stage: UnsafeCell<presentation::Stage>,
}
fn label(id: u16) -> &'static [u8] {
    unsafe {
        app()
            .resources
            .translate_terminated(id)
            .text()
            .bytes()
            .unwrap_or_default()
    }
}
fn bytes(p: *const u8) -> &'static [u8] {
    unsafe { CStr::from_ptr(p.cast()).to_bytes() }
}
struct Fonts<'a> {
    display: &'a Display,
    icons: bool,
    extensions: bool,
    font: i32,
    measuring: bool,
}
impl Chrome for Fonts<'_> {
    fn icons(&self) -> bool {
        self.icons
    }
    fn extensions(&self) -> bool {
        self.extensions
    }
    fn label(&self, h: u32) -> Option<&[u8]> {
        Some(match h {
            HEADER_ROOT => label(STR_SD_CARD),
            HEADER_PICKER => label(STR_SELECT_FIRMWARE_FILE),
            EMPTY => label(STR_NO_FILES_FOUND),
            NO_BIN => label(STR_NO_BIN_FILES),
            ELLIPSIS => c"…".to_bytes(),
            0x80000008 => b"trash",
            _ => return None,
        })
    }
    fn footer(&self, home: bool, rows: bool, select: bool) -> [&[u8]; 4] {
        let mut labels = [
            if home { STR_HOME } else { STR_BACK },
            if select { STR_SELECT } else { STR_OPEN },
            STR_DIR_UP,
            STR_DIR_DOWN,
        ]
        .map(|id| label(id).as_ptr());
        if !rows {
            labels[1..].fill(c"".as_ptr().cast());
        }
        crate::app::buttons::map_labels(&mut labels);
        labels.map(bytes)
    }
    fn icon(&self, name: &[u8]) -> Option<&[u8]> {
        let id = application::file_icon(name);
        [0u8, 1, 2, 3, 4, 5]
            .get(id as usize)
            .map(core::slice::from_ref)
    }
}
impl<'a> Fonts<'a> {
    fn sample(display: &'a Display) -> Option<(Self, Layout)> {
        let mut l = Layout::default();
        let a = app();
        unsafe {
            a.child_drawing?
                .sample_theme(a.resources, &mut l.theme, ThemeMode::List)
        }
        .ok()?;
        let (icons, extensions) = crate::app::reader_layout::files(&mut l);
        let f = Self {
            display,
            icons,
            extensions,
            font: l.theme.small_font,
            measuring: false,
        };
        Some((f, l))
    }
    fn resolve<'b>(
        &'b self,
        v: View<'b>,
        h: u32,
        feedback: Option<&Feedback>,
        buf: &'b mut [u8; 512],
    ) -> Option<&'b [u8]> {
        Some(match h {
            HEADER_FOLDER => v.path.rsplit(|&b| b == b'/').next()?,
            PATH => v.path_text(feedback?, (&mut buf[..256]).try_into().ok()?)?,
            0x80000120..=0x80000123 => {
                let f = feedback?;
                self.footer(f.back_home != 0, f.has_rows != 0, f.select_file != 0)
                    [(h - 0x80000120) as usize]
            }
            PATH_SUFFIX..=0x1fffffff => v.path.get((h - PATH_SUFFIX) as usize..)?,
            1..PATH_SUFFIX => {
                let i = (h as usize - 1) / 4;
                match h % 4 {
                    1 => {
                        let n = v.label(i, self.icons, buf)?;
                        &buf[..n]
                    }
                    2 => {
                        let ext = v.extension(i, self.extensions)?;
                        // The view caps the visible extension at 15 bytes. The device
                        // measures through the terminator of the original name.
                        if ext.len() == 15 {
                            let name = v.get(i)?;
                            &name[name.iter().rposition(|&b| b == b'.')?..]
                        } else {
                            ext
                        }
                    }
                    0 => v.get(i)?,
                    _ => return None,
                }
            }
            _ => self.label(h)?,
        })
    }
    fn text(&self, v: View<'_>, h: u32, feedback: Option<&Feedback>) -> Option<*const u8> {
        // SAFETY: The render token excludes another painter. Each native
        // callback consumes the prior label before asking for the next one.
        let buf = unsafe { &mut *self.display.scratch.get() };
        let s = self.resolve(v, h, feedback, buf)?;
        Some(if s == b"/" {
            c"/".as_ptr().cast()
        } else if s.is_empty() {
            c"".as_ptr().cast()
        } else {
            s.as_ptr()
        })
    }
}
impl Metrics for Fonts<'_> {
    fn generation(&self) -> Option<u32> {
        let owner = unsafe {
            &*app()
                .resources
                .font_owner
                .get()
                .cast::<crate::font_registry::Owner>()
        };
        self.measuring.then(|| unsafe {
            (*owner.registry.generation).load(core::sync::atomic::Ordering::Acquire)
        })
    }
    fn chrome(&self) -> &dyn Chrome {
        self
    }
    fn icon_width(&self, _: &[u8]) -> i16 {
        24
    }
    fn width(&mut self, v: View<'_>, h: u32, f: i32, b: u8) -> Result<i32, Error> {
        // SAFETY: Only this render task measures rows. The loan ends before the next callback.
        let buf = unsafe { &mut *self.display.scratch.get() };
        let text = self.resolve(v, h, None, buf).ok_or(Error::Invalid)?;
        let services = app().resources;
        // SAFETY: The width leaf reads only the borrowed text and returns synchronously.
        Ok(unsafe { services.text_width(abi::Text::from_bytes(text), f, b) })
    }
    fn height(&mut self, v: View<'_>, h: u32, f: i32, b: u8, n: u8, w: i16) -> Result<i32, Error> {
        // SAFETY: Only this render task measures rows. The loan ends before the next callback.
        let buf = unsafe { &mut *self.display.scratch.get() };
        let text = self.resolve(v, h, None, buf).ok_or(Error::Invalid)?;
        let services = app().resources;
        // SAFETY: The wrapper reads the text before this measurement returns.
        Ok(unsafe { services.wrapped_height(abi::Text::from_bytes(text), f, w, b, n) } as i32)
    }
    fn line(&mut self, f: i32) -> Result<i32, Error> {
        Ok(unsafe { app().resources.line_height(f) })
    }
    fn split(&mut self, v: View<'_>, h: u32, f: i32, b: u8, w: i16) -> Option<(u16, u16)> {
        // SAFETY: The render task finishes fitting this row before reusing the buffer.
        let buf = unsafe { &mut *self.display.scratch.get() };
        let text = self.resolve(v, h, None, buf)?;
        let fit = Fit {
            services: Measure::Resources(app().resources),
            font: f,
            bold: b != 0,
            width: w.into(),
        };
        if fit.measure(text) <= w.into() {
            return None;
        }
        let mut lines = [Text::default(), Text::default()];
        if fit.wrap(text, &mut lines).ok()? != 2 {
            return None;
        }
        Cuts::split(text, lines[0].bytes(), lines[1].bytes())
    }
    fn prewarm(&mut self, view: View<'_>, first: usize, count: usize) {
        struct Batch<'a> {
            fonts: &'a Fonts<'a>,
            view: View<'a>,
            first: usize,
            count: usize,
        }
        unsafe extern "C" fn row(p: *const c_void, i: u32) -> *const u8 {
            let b = &*p.cast::<Batch<'_>>();
            if i as usize == b.count {
                return card::terminated(b.view.path);
            }
            if i as usize > b.count {
                return c"…".as_ptr().cast();
            }
            b.fonts
                .text(b.view, (b.first as u32 + i) * 4 + 1, None)
                .unwrap_or(ptr::null())
        }
        unsafe {
            let owner = app()
                .resources
                .font_owner
                .get()
                .cast::<crate::font_registry::Owner>();
            if (*owner).registry.fallback(self.font) == 0 {
                return;
            }
            let batch = Batch {
                fonts: self,
                view,
                first,
                count,
            };
            let p = ptr::from_ref(&batch).cast();
            let provider = app().resources.text_provider();
            for i in 0..=count as u32 {
                let s = row(p, i);
                if s.is_null() || *s == 0 {
                    continue;
                }
                let id = crate::textm::xp_native_resolve(
                    &provider,
                    self.font,
                    s,
                    CStr::from_ptr(s.cast()).to_bytes().len(),
                    0,
                );
                if id == self.font {
                    continue;
                }
                if crate::font_sd::control(owner).face(id).is_some() {
                    crate::font_sd::xp_sd_font_prewarm(
                        owner,
                        id,
                        row,
                        p,
                        count as u32 + 2,
                        1,
                        0,
                        0,
                        1,
                    );
                }
                break;
            }
        }
    }
}

struct Binding<'a> {
    fonts: &'a Fonts<'a>,
    loan: Loan<'a>,
}
unsafe extern "C" fn text(p: *mut c_void, h: u32) -> *const u8 {
    let b = &*p.cast::<Binding<'_>>();
    b.fonts
        .text(b.loan.view, h, Some(b.loan.feedback))
        .unwrap_or(ptr::null())
}
#[cfg(all(feature = "display-uc8253", crust_shipping))]
#[inline(never)]
pub(in crate::app) unsafe fn replay_label(d: &Display, h: u32) -> *const u8 {
    let raw = d.visit.get();
    // The loop may be publishing input. Borrow only render-owned fields.
    let Some(f) = (*raw).completed.as_ref() else {
        return ptr::null();
    };
    let Some((fonts, _)) = Fonts::sample(d) else {
        return ptr::null();
    };
    let directory = &(*raw).directory;
    let path = if directory.is_empty() {
        b"/"
    } else {
        directory.bytes()
    };
    fonts
        .text(View::live(path, &(*raw).rows), h, Some(&f.feedback))
        .unwrap_or(ptr::null())
}
#[cfg(not(feature = "band-only"))]
extern "C" fn valid(_: *mut c_void, _: u32, g: u32) -> u8 {
    (g == 1) as u8
}
struct Target<'a> {
    fonts: &'a Fonts<'a>,
    /// The drop after the refresh publishes the record of this list.
    #[cfg(all(feature = "display-uc8253", crust_shipping))]
    pending: Option<Live>,
}
#[cfg(all(feature = "display-uc8253", crust_shipping))]
impl Binding<'_> {
    fn labels(&mut self) -> Labels {
        Labels {
            kind: displayed::FILES,
            flag: long_header(&self.loan),
            overlay: false,
            text,
            owner: ptr::from_mut(self).cast(),
            header: ptr::null_mut(),
        }
    }
}
/// Preserve the physical plan budget for an untruncated path containing thousands of
/// combining marks.
#[cfg(all(feature = "display-uc8253", crust_shipping))]
fn long_header(loan: &Loan<'_>) -> bool {
    loan.feedback.path_truncated == 0 && loan.view.path.len() > 3 * 1024 && {
        let glyphs = loan.view.path.iter().filter(|&&b| b & 0xc0 != 0x80).count();
        3 * glyphs + 26 * glyphs.div_ceil(32) > 13 * 1024
    }
}
#[cfg(all(feature = "display-uc8253", crust_shipping))]
impl Target<'_> {
    fn prepare(&mut self, loan: Loan<'_>) -> Option<()> {
        let d = self.fonts.display;
        let mut binding = Binding {
            fonts: self.fonts,
            loan,
        };
        let labels = binding.labels();
        // The render token pins the display, its rows and commands.
        unsafe {
            displayed::prepare_shelf(
                displayed::slot(d.slot.get()),
                loan.commands,
                &labels,
                &mut self.pending,
            );
            self.pending.as_ref()?.retain(
                displayed::FILES,
                labels.flag,
                loan.commands.len() as u16,
                Displayed::Files(loan.commands.as_ptr(), d),
            );
            Some(())
        }
    }
}
impl Surface<u32> for Target<'_> {
    fn source(&self) -> Option<u32> {
        let d = self.fonts.display;
        #[cfg(all(feature = "display-uc8253", crust_shipping))]
        let pending = self.pending.is_some();
        #[cfg(not(all(feature = "display-uc8253", crust_shipping)))]
        let pending = false;
        (pending || d.current()).then_some(d.serial.get())
    }
    fn uses_bands(&self) -> bool {
        cfg!(all(feature = "display-uc8253", crust_shipping))
    }
    fn wait_for_input(&self) -> bool {
        cfg!(feature = "band-only")
    }
    fn requeue(&mut self) {
        app().request(false)
    }
    fn forget(&mut self, _: u32) {
        // Releasing a prepared plan publishes its record. On a stale paint,
        // release first and forget that record before requesting a retry.
        #[cfg(all(feature = "display-uc8253", crust_shipping))]
        drop(self.pending.take());
        self.fonts.display.forget()
    }
    fn transfer(&mut self) {
        unsafe { (app().resources.refresh)(Refresh::Fast as u8) };
    }
}
impl presentation::Target<u32> for Target<'_> {
    fn encode_before_loan(&self) -> bool {
        self.uses_bands()
    }
    #[cfg(all(feature = "display-uc8253", crust_shipping))]
    fn band(&mut self, loan: Loan<'_>, _: &mut Cuts) -> Option<u32> {
        self.prepare(loan)?;
        let d = self.fonts.display;
        d.serial.set(d.serial.get().wrapping_add(1));
        Some(d.serial.get())
    }
    #[cfg(not(all(feature = "display-uc8253", crust_shipping)))]
    fn band(&mut self, _: Loan<'_>, _: &mut Cuts) -> Option<u32> {
        None
    }
    #[cfg(not(feature = "band-only"))]
    fn buffered(&mut self, loan: Loan<'_>) -> Option<u32> {
        let d = self.fonts.display;
        let mut b = Binding {
            fonts: self.fonts,
            loan,
        };
        let paint = Paint {
            context: ptr::from_mut(&mut b).cast(),
            clear: None,
            text: None,
            resource_valid: Some(valid),
            resource: Some(draw),
        };
        let view = SceneView {
            commands: loan.commands.as_ptr(),
            command_count: loan.commands.len() as u16,
            generation: 1,
            text: ptr::null(),
            text_len: 0,
            interactions: ptr::null(),
            interaction_count: 0,
            refresh: Refresh::None as u8,
            reserved: 0,
        };
        if unsafe { scene::paint(app().resources, &view, &paint) } == 0 {
            return None;
        }
        d.serial.set(d.serial.get().wrapping_add(1));
        Some(d.serial.get())
    }
    #[cfg(feature = "band-only")]
    fn buffered(&mut self, _: Loan<'_>) -> Option<u32> {
        None
    }
}
impl Display {
    pub(super) unsafe fn init(p: *mut Self) {
        (&raw mut (*p).slot).write(UnsafeCell::new(EMPTY_SLOT));
        (&raw mut (*p).serial).write(Cell::new(0));
        (&raw mut (*p).visit).write(Cell::new(ptr::null_mut()));
        (&raw mut (*p).scratch).write(UnsafeCell::new([0; 512]));
        (&raw mut (*p).stage).write(UnsafeCell::new(Default::default()));
    }
    fn current(&self) -> bool {
        #[cfg(not(all(feature = "display-uc8253", crust_shipping)))]
        {
            self.serial.get() != 0
        }
        #[cfg(all(feature = "display-uc8253", crust_shipping))]
        unsafe {
            option_popup::current_source() == self.slot.get().cast()
        }
    }
    pub(super) fn forget(&self) {
        #[cfg(all(feature = "display-uc8253", crust_shipping))]
        scene::shown_list::withdraw(self.slot.get().cast::<displayed::Record>())
    }
    pub(super) fn forget_before_load(&self, e: Effect) {
        if matches!(e.kind, file::ROOT | file::PARENT | file::DIRECTORY) {
            self.forget()
        }
    }
    // The model lock validates only the publication key. Resolve labels
    // and check the immutable row loan outside that lock, under the token.
    #[cfg(all(feature = "display-uc8253", crust_shipping))]
    #[inline(never)]
    unsafe fn popup_source(&self, raw: *mut Visit, mut lock: Locked) -> Option<()> {
        let frame = (*raw).completed.as_ref()?;
        if self.serial.get() != frame.key.source || !lock.with(|m| m.current(frame.key)) {
            return None;
        }
        let directory = &(*raw).directory;
        let path = if directory.is_empty() {
            b"/"
        } else {
            directory.bytes()
        };
        let loan = Loan::checked(path, &(*raw).rows, &(*raw).commands, frame)?;
        let (fonts, _) = Fonts::sample(self)?;
        (loan.label_signature(&fonts)? == frame.labels).then_some(())
    }
    pub(super) unsafe fn render(&self, raw: *mut Visit, lock: Locked<'_>, popup: &Widget) -> bool {
        self.visit.set(raw);
        if popup.active() {
            #[cfg(all(feature = "display-uc8253", crust_shipping))]
            if self.current() && self.popup_source(raw, lock).is_some() {
                return option_popup::file_options(self.slot.get().cast(), popup.raw());
            }
            #[cfg(not(feature = "band-only"))]
            return option_popup::file_plain(popup.raw());
            #[cfg(feature = "band-only")]
            return false;
        }
        self.render_rows(raw, lock)
    }
    // The popup replays the previous list. Keep measurement and publication
    // scratch out of that path, including its SD glyph error continuation.
    #[inline(never)]
    unsafe fn render_rows(&self, raw: *mut Visit, mut lock: Locked) -> bool {
        let Some((mut fonts, layout)) = Fonts::sample(self) else {
            return false;
        };
        #[cfg(all(feature = "display-uc8253", crust_shipping))]
        let owner = app().resources.font_owner.get().cast();
        #[cfg(all(feature = "display-uc8253", crust_shipping))]
        {
            fonts.measuring = crate::ui_plan::files::xp_font_files_begin(owner);
        }
        let target_fonts = Fonts { ..fonts };
        let frame = presentation::Frame::new(
            &(*raw).directory,
            &(*raw).rows,
            &mut (*raw).commands,
            &mut (*raw).prewarmed,
            &mut (*raw).completed,
        );
        let mut target = Target {
            fonts: &target_fonts,
            #[cfg(all(feature = "display-uc8253", crust_shipping))]
            pending: None,
        };
        let result = frame.paint(
            &mut lock,
            layout,
            &mut fonts,
            &mut target,
            &mut *self.stage.get(),
        );
        drop(target);
        #[cfg(all(feature = "display-uc8253", crust_shipping))]
        if fonts.measuring {
            crate::ui_plan::files::xp_font_files_cancel(owner);
        }
        result.is_ok()
    }
    pub(super) fn exit(&self, v: &mut Visit) {
        #[cfg(not(all(feature = "display-uc8253", crust_shipping)))]
        v.model.close();
        #[cfg(all(feature = "display-uc8253", crust_shipping))]
        v.exit(
            |r| self.current() && self.serial.get() == *r,
            |nav| list_navigation::handoff_files(self.slot.get().cast(), nav),
        );
        self.forget()
    }
}
// Keep Files scratch off the Menu and Chapters replay stacks.
#[cfg(all(feature = "display-uc8253", crust_shipping))]
#[inline(never)]
pub(in crate::app) fn replay(
    nav: &mut presentation::Navigation<u32>,
    delivery: &mut Rebuild<'_>,
) -> bool {
    let Some(display) = (unsafe { allocate(|out| Display::init(out)) }) else {
        return false;
    };
    // Keep the sample in one place. Its layout is large.
    let mut sample = Fonts::sample(&display);
    let Some((fonts, layout)) = &mut sample else {
        return false;
    };
    let owner = unsafe { app().resources.font_owner.get().cast() };
    fonts.measuring = unsafe { crate::ui_plan::files::xp_font_files_begin(owner) };
    let target_fonts = Fonts { ..*fonts };
    // The native navigation owner holds the render token for this entire loan.
    let key = nav.key;
    let result = nav.replay(
        &&Card::default(),
        layout,
        fonts,
        |k| k == key,
        |_, view, commands, feedback| {
            let mut binding = Binding {
                fonts: &target_fonts,
                loan: Loan {
                    view,
                    commands,
                    feedback,
                },
            };
            let labels = binding.labels();
            unsafe { delivery.record(commands, &labels) }
        },
    );
    if fonts.measuring {
        unsafe { crate::ui_plan::files::xp_font_files_cancel(owner) };
    }
    result
}

#[cfg(not(feature = "band-only"))]
unsafe extern "C" fn draw(
    p: *mut c_void,
    _: *const xp_core::glyph::GlyphTarget,
    cmd: *const xp_ui::scene::Command,
    clip: xp_ui::scene::Rect,
) {
    use crate::app::{header, icons};
    let b = &*p.cast::<Binding<'_>>();
    let c = &*cmd;
    let services = app().resources;
    match c.resource {
        FOOTER => {
            let f = b.loan.feedback;
            let mut labels = [STR_BACK, STR_OPEN, STR_DIR_UP, STR_DIR_DOWN];
            if f.back_home != 0 {
                labels[0] = STR_HOME
            }
            if f.select_file != 0 {
                labels[1] = STR_SELECT
            }
            let mut labels = labels.map(|id| services.translate_terminated(id));
            if f.has_rows == 0 {
                labels[1..].fill(abi::TerminatedText::from_cstr(c""))
            }
            services.draw_footer(&labels)
        }
        0x80000008 => icons::draw(1, c.rect, clip, c.paint),
        h => {
            let label = text(p, h);
            if label.is_null() {
                return;
            }
            let bytes = CStr::from_ptr(label.cast()).to_bytes();
            let label = abi::Text::from_bytes(bytes);
            if matches!(h, HEADER_PICKER | HEADER_ROOT | HEADER_FOLDER) {
                header::reader(c.rect, label, true)
            } else if c.kind == xp_ui::scene::Kind::Bitmap as u8 {
                let id = application::file_icon(bytes);
                let bits = numbered_icon(id, 24);
                if !bits.is_null() {
                    icons::file(bits, c.rect, clip, c.paint)
                }
            } else {
                services.draw_text(cmd, clip, label)
            }
        }
    }
}

// Only the native-width shipping probe stores a wider, pointer-bearing record.
// The screen owns the backing until withdrawal, just as on the device.
#[cfg(all(crust_shipping, target_pointer_width = "64"))]
type Backing = mem::MaybeUninit<displayed::Record>;
#[cfg(all(crust_shipping, target_pointer_width = "64"))]
const EMPTY_SLOT: Backing = mem::MaybeUninit::uninit();

#[cfg(not(all(crust_shipping, target_pointer_width = "64")))]
type Backing = [u32; 18];
#[cfg(not(all(crust_shipping, target_pointer_width = "64")))]
const EMPTY_SLOT: Backing = [0; 18];
