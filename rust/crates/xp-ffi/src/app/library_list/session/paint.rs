//! Render-owned staging and one bounded row loan. The retained renderer
//! borrows this same frame until the source is forgotten or handed off.
use super::*;
#[cfg(all(feature = "display-uc8253", crust_shipping))]
use application::epub::children::displayed::{self, Rebuild, Rows};
use application::{
    epub::option_popup,
    scene,
    text_fit::{Fit, Measure},
};
use core::ffi::CStr;
use row_presenter::{Commands, Cuts, Key, Prepared, Surface};
#[cfg(not(all(feature = "display-uc8253", crust_shipping)))]
use xp_ui::ffi::{Paint, SceneView};
use xp_ui::{
    home::{
        library_view::{self, Feedback, *},
        rows::{Resources, Row},
        tabs,
    },
    reader_chrome::{hits::Control, runtime::ThemeMode},
    scene::{Arena, Error, Refresh},
};

#[repr(C)]
pub(in crate::app) struct HeaderHits {
    pub(in crate::app) controls: [Control; 3],
    pub(in crate::app) count: u8,
    // Only the buffered SDK frame needs the native header properties.
    #[cfg(not(feature = "band-only"))]
    pub(in crate::app) scratch: MaybeUninit<[usize; 516]>,
    #[cfg(feature = "band-only")]
    pub(in crate::app) scratch: MaybeUninit<[usize; 96]>,
}
#[derive(Default)]
pub(in crate::app) struct Window {
    rows: Vec<rows::Entry>,
    first: u16,
    count: usize,
    title: Text,
    position: [u8; 32],
    footer: [*const u8; 4],
    empty: u16,
    feedback: Feedback,
}
impl Window {
    fn text(&self, h: u32) -> *const u8 {
        let id = match h {
            1..0x10000000 => {
                return self
                    .rows
                    .get(((h - 1) / 4) as usize)
                    .map_or(ptr::null(), |r| r.text(h))
            }
            HEADER => return self.title.wire().data,
            POSITION => return self.position.as_ptr(),
            EMPTY => self.empty,
            NO_RESULTS => STR_LIBRARY_NO_RESULTS,
            UNAVAILABLE => STR_LIBRARY_SEARCH_UNAVAILABLE,
            0x80000120..=0x80000123 => return self.footer[(h - 0x80000120) as usize],
            h if (tabs::LABEL..tabs::LABEL + 3).contains(&h) => [
                STR_LIBRARY_TAB_RECENT,
                STR_LIBRARY_TAB_TITLE,
                STR_LIBRARY_TAB_AUTHOR,
            ][(h - tabs::LABEL) as usize],
            h if h > HELP && h <= HELP + 4 => [
                STR_LIBRARY_HOLD_SORT,
                STR_LIBRARY_HOLD_OPTIONS,
                STR_HOLD_OPEN_TO_DELETE,
                STR_LIBRARY_HOLD_GROUPS,
            ][(h - HELP - 1) as usize],
            _ => return ptr::null(),
        };
        label(id).data
    }
    fn value(&self, h: u32) -> Result<&[u8], Error> {
        // Every fourth row handle names a single icon byte, with no terminator.
        if (1..0x10000000).contains(&h) && h.is_multiple_of(4) {
            let row = self
                .rows
                .get(((h - 1) / 4) as usize)
                .ok_or(Error::Invalid)?;
            return Ok(core::slice::from_ref(&row.icon));
        }
        let p = self.text(h);
        if p.is_null() {
            return Err(Error::Invalid);
        }
        // SAFETY: remaining non-null handles name terminated window text or static labels.
        Ok(unsafe { CStr::from_ptr(p.cast()).to_bytes() })
    }
    fn footer(&mut self) {
        let f = &self.feedback;
        self.footer = [
            if f.back_home != 0 { STR_HOME } else { STR_BACK },
            match f.confirm {
                0 => STR_TOGGLE,
                1 => STR_SELECT,
                _ => STR_OPEN,
            },
            if f.search != 0 {
                STR_SEARCH
            } else {
                STR_DIR_UP
            },
            STR_DIR_DOWN,
        ]
        .map(|id| label(id).data);
        crate::app::buttons::map_labels(&mut self.footer);
    }
}
struct Loan<'a> {
    s: &'a State,
    shelf: &'a mut Shelf,
    window: &'a mut Window,
    cuts: &'a mut Cuts,
    replay: bool,
    measuring: bool,
}
fn generation(measuring: bool) -> Option<u32> {
    measuring.then(|| unsafe {
        let owner = &*current()
            .resources
            .font_owner
            .get()
            .cast::<crate::font_registry::Owner>();
        (*owner.registry.generation).load(core::sync::atomic::Ordering::Acquire)
    })
}
impl Resources for Loan<'_> {
    fn position(&mut self, i: i32, n: u16, groups: bool) -> Result<(), Error> {
        let id = if groups {
            STR_LIBRARY_GROUP_POSITION
        } else {
            STR_LIBRARY_POSITION
        };
        unsafe {
            (physical().position)(
                self.window.position.as_mut_ptr(),
                label(id).data,
                i,
                n.into(),
            )
        }
        Ok(())
    }
    fn window(&mut self, first: u16, n: u16) -> Result<(), Error> {
        self.window.first = first;
        self.window.count = self.shelf.window(
            self.s,
            first,
            n,
            &mut self.window.rows,
            self.cuts,
            self.replay,
        )?;
        Ok(())
    }
    fn row(&mut self, index: u16) -> Result<Row, Error> {
        let i = index.wrapping_sub(self.window.first) as usize;
        if i >= self.window.count {
            return Err(Error::Invalid);
        }
        Ok(self.window.rows[i].row(i))
    }
    fn line(&mut self, f: i32) -> Result<i32, Error> {
        Ok(unsafe { current().resources.line_height(f) })
    }
    fn width(&mut self, h: u32, f: i32, b: u8) -> Result<i32, Error> {
        Ok(unsafe {
            current()
                .resources
                .text_width(abi::Text::from_bytes(self.window.value(h)?), f, b)
        })
    }
    fn height(&mut self, h: u32, f: i32, b: u8, n: u8, w: i16) -> Result<i32, Error> {
        let services = current().resources;
        let text = self.window.value(h)?;
        let g = generation(self.measuring && n == 2 && h % 4 == 1);
        self.cuts.measure(h, (f, b), w, g, || {
            let height =
                unsafe { services.wrapped_height(abi::Text::from_bytes(text), f, w, b, n) } as i32;
            let split = if g.is_some() && height == 2 * unsafe { services.line_height(f) } {
                let fit = Fit {
                    services: Measure::Resources(services),
                    font: f,
                    bold: b != 0,
                    width: w.into(),
                };
                let mut lines = [Text::default(), Text::default()];
                if fit.measure(text) > w.into() && fit.wrap(text, &mut lines) == Ok(2) {
                    Cuts::split(text, lines[0].bytes(), lines[1].bytes())
                } else {
                    None
                }
            } else {
                None
            };
            Ok((height, split))
        })
    }
}
#[inline(never)]
pub(super) fn theme() -> Layout {
    let mut l = Layout::default();
    let a = current();
    if let Some(d) = a.child_drawing {
        let _ = unsafe { d.sample_theme(a.resources, &mut l.theme, ThemeMode::List) };
    }
    l
}
pub(super) struct Frame {
    commands: Commands,
    window: Window,
    hits: hits::Layout,
    header: UnsafeCell<HeaderHits>,
    cuts: Cuts,
    slot: UnsafeCell<[u32; 18]>,
    receipt: Option<(Key<u32>, usize, u64)>,
    // Keep the synchronous descriptors off the header layout stack.
    #[cfg(not(all(feature = "display-uc8253", crust_shipping)))]
    view: MaybeUninit<SceneView>,
    #[cfg(not(all(feature = "display-uc8253", crust_shipping)))]
    paint: MaybeUninit<Paint>,
    #[cfg(all(feature = "display-uc8253", crust_shipping))]
    labels: MaybeUninit<displayed::Labels>,
}
impl Frame {
    pub(super) unsafe fn init(p: *mut Self) {
        (&raw mut (*p).commands).write(Default::default());
        (&raw mut (*p).window).write(Default::default());
        (&raw mut (*p).hits).write(Default::default());
        let header = (&raw mut (*p).header).cast::<HeaderHits>();
        (&raw mut (*header).controls).write(Default::default());
        (&raw mut (*header).count).write(0);
        (&raw mut (*p).cuts).write(Default::default());
        (&raw mut (*p).slot).write(Default::default());
        (&raw mut (*p).receipt).write(None);
    }
    #[inline(never)]
    fn build(
        &mut self,
        s: &State,
        shelf: &mut Shelf,
        replay: bool,
        measuring: bool,
    ) -> Result<usize, Error> {
        let w = &mut self.window;
        let title = if s.degraded != 0 {
            STR_LIBRARY_TITLE_UNSORTED
        } else {
            STR_LIBRARY
        };
        if shelf.query.is_empty() {
            w.title.assign(rows::translated(title))
        } else {
            w.title
                .assign_parts(&["“".as_bytes(), shelf.query.bytes(), "”".as_bytes()])
        }
        .map_err(|_| Error::Invalid)?;
        w.empty = if s.opened_only != 0 && s.active_tab == 0 && shelf.count() > 0 {
            STR_LIBRARY_NO_OPENED
        } else {
            STR_LIBRARY_EMPTY
        };
        let mut layout = theme();
        unsafe { (physical().layout)(&mut layout) };
        let facts = shelf.facts(s);
        self.header.get_mut().count = 0;
        if self.commands.is_empty() {
            self.commands.reserve(48)?;
        }
        let mut loan = Loan {
            s,
            shelf,
            window: w,
            cuts: &mut self.cuts,
            replay,
            measuring,
        };
        'grow: loop {
            let mut state = *s;
            for pass in 0..=8 {
                self.hits = Default::default();
                let mut arena = Arena::with_hit_sink(&mut self.commands, &mut self.hits)?;
                let feedback =
                    match library_view::view(&mut arena, &state, facts, &layout, &mut loan) {
                        Err(Error::Capacity) => {
                            self.commands.grow(false)?;
                            continue 'grow;
                        }
                        other => other?,
                    };
                let count = arena.finish(Refresh::Fast, 1)?.commands.len();
                if feedback.list.follow == 0 || pass == 8 {
                    loan.window.feedback = feedback;
                    loan.window.footer();
                    if facts.books != 0 && loan.window.count > 0 && !replay {
                        unsafe { (physical().page)(loan.window.first, loan.window.text(1)) };
                    }
                    if !replay {
                        loan.cuts
                            .save(&mut self.commands[..count], generation(measuring));
                    }
                    return Ok(count);
                }
                *state.nav_mut() = feedback.list;
            }
        }
    }
    fn signature(&self, n: usize) -> u64 {
        let commands = &self.commands[..n];
        let mut hash = row_presenter::signature(commands);
        for c in commands {
            let h = c.resource;
            if h == FOOTER {
                for p in self.window.footer {
                    hash =
                        row_presenter::extend(hash, unsafe { CStr::from_ptr(p.cast()).to_bytes() })
                }
            } else if let Ok(text) = self.window.value(h) {
                hash = row_presenter::extend(hash, text);
            }
        }
        hash
    }
    pub(super) fn exit(&mut self, s: &mut Shelf, _snapshot: &State) {
        #[cfg(all(feature = "display-uc8253", crust_shipping))]
        {
            let slot = self.slot.get().cast();
            if unsafe { option_popup::current_source() } == slot {
                if self.receipt.is_some() {
                    application::epub::children::list_navigation::handoff_library(
                        slot,
                        Navigation {
                            state: *_snapshot,
                            query: mem::take(&mut s.query),
                        },
                    );
                }
            }
            scene::shown_list::withdraw(slot.cast::<displayed::Record>());
        }
        s.close()
    }
}
struct Target {
    #[cfg(all(feature = "display-uc8253", crust_shipping))]
    slot: *mut c_void,
    /// The drop after the refresh publishes the record of this list.
    #[cfg(all(feature = "display-uc8253", crust_shipping))]
    pending: Option<displayed::Live>,
    serial: u32,
}
impl Surface<u32> for Target {
    fn source(&self) -> Option<u32> {
        #[cfg(all(feature = "display-uc8253", crust_shipping))]
        if self.pending.is_none() && unsafe { option_popup::current_source() } != self.slot {
            return None;
        }
        Some(self.serial)
    }
    fn uses_bands(&self) -> bool {
        cfg!(all(feature = "display-uc8253", crust_shipping))
    }
    fn wait_for_input(&self) -> bool {
        cfg!(feature = "band-only")
    }
    fn forget(&mut self, _: u32) {
        #[cfg(all(feature = "display-uc8253", crust_shipping))]
        {
            drop(self.pending.take());
            scene::shown_list::withdraw(self.slot.cast::<displayed::Record>());
        }
    }
    fn requeue(&mut self) {
        current().request(false)
    }
    fn transfer(&mut self) {
        unsafe { (current().resources.refresh)(Refresh::Fast as u8) }
    }
}
#[cfg(not(all(feature = "display-uc8253", crust_shipping)))]
#[repr(C)]
struct Binding {
    header: *mut HeaderHits,
    window: *const Window,
}
#[cfg(not(all(feature = "display-uc8253", crust_shipping)))]
extern "C" fn valid(_: *mut c_void, _: u32, g: u32) -> u8 {
    (g == 1) as u8
}
#[cfg(all(feature = "display-uc8253", crust_shipping))]
unsafe extern "C" fn text(p: *mut c_void, h: u32) -> *const u8 {
    (*p.cast::<Window>()).text(h)
}
#[cfg(all(feature = "display-uc8253", crust_shipping))]
#[inline(never)]
pub(in crate::app) fn replay_label(window: &Window, h: u32) -> *const u8 {
    window.text(h)
}
#[cfg(not(feature = "band-only"))]
unsafe extern "C" fn draw(
    p: *mut c_void,
    _: *const xp_core::glyph::GlyphTarget,
    c: *const xp_ui::scene::Command,
    clip: xp_ui::scene::Rect,
) {
    let b = &*p.cast::<Binding>();
    let window = &*b.window;
    let h = (*c).resource;
    if h == FOOTER {
        let f = window.feedback;
        let labels = [
            if f.back_home != 0 { STR_HOME } else { STR_BACK },
            match f.confirm {
                0 => STR_TOGGLE,
                1 => STR_SELECT,
                _ => STR_OPEN,
            },
            if f.search != 0 {
                STR_SEARCH
            } else {
                STR_DIR_UP
            },
            STR_DIR_DOWN,
        ]
        .map(|id| current().resources.translate_terminated(id));
        current().resources.draw_footer(&labels)
    } else {
        (physical().draw)(c, clip, window.text(h), b.header)
    }
}
impl Target {
    fn new(frame: &Frame) -> Self {
        Self {
            #[cfg(all(feature = "display-uc8253", crust_shipping))]
            slot: frame.slot.get().cast(),
            #[cfg(all(feature = "display-uc8253", crust_shipping))]
            pending: None,
            serial: frame.receipt.map_or(0, |r| r.0.source),
        }
    }
    #[cfg(all(feature = "display-uc8253", crust_shipping))]
    #[inline(never)]
    fn prepare(&mut self, frame: &mut Frame, n: usize) -> Result<(), Error> {
        self.serial = self.serial.wrapping_add(1);
        frame.lend();
        let slot = displayed::slot(frame.slot.get());
        let commands = &frame.commands[..n];
        // The render token pins the frame until its source is forgotten.
        unsafe {
            let labels = frame.labels.assume_init_ref();
            displayed::prepare_shelf(slot, commands, labels, &mut self.pending)
        };
        let Some(shown) = &self.pending else {
            return Err(Error::Invalid);
        };
        let rows = Rows::Library(frame.commands.as_ptr(), &frame.window, frame.header.get());
        unsafe { shown.retain(displayed::LIBRARY, false, n as u16, rows) };
        Ok(())
    }
    #[cfg(not(all(feature = "display-uc8253", crust_shipping)))]
    #[inline(never)]
    fn prepare(&mut self, frame: &mut Frame, n: usize) -> Result<(), Error> {
        let b = &mut Binding {
            header: frame.header.get(),
            window: &frame.window,
        };
        let _paint = frame.paint.write(Paint {
            context: ptr::from_mut(b).cast(),
            clear: None,
            text: None,
            resource_valid: Some(valid),
            #[cfg(not(feature = "band-only"))]
            resource: Some(draw),
            #[cfg(feature = "band-only")]
            resource: None,
        });
        let _view = frame.view.write(SceneView {
            commands: frame.commands.as_ptr(),
            command_count: n as u16,
            generation: 1,
            text: ptr::null(),
            text_len: 0,
            interactions: ptr::null(),
            interaction_count: 0,
            refresh: 0,
            reserved: 0,
        });
        self.serial = self.serial.wrapping_add(1);
        #[cfg(not(feature = "band-only"))]
        if unsafe { scene::paint(current().resources, _view, _paint) } != 0 {
            return Ok(());
        }
        Err(Error::Invalid)
    }
}
#[cfg(all(feature = "display-uc8253", crust_shipping))]
impl Frame {
    /// Lend the labels from the owner allocation, off the header route.
    fn lend(&mut self) {
        self.labels.write(displayed::Labels {
            kind: displayed::LIBRARY,
            flag: false,
            overlay: false,
            text,
            owner: ptr::from_ref(&self.window).cast_mut().cast(),
            header: self.header.get(),
        });
    }
}
struct Fonts(bool);
impl Fonts {
    fn begin() -> Self {
        #[cfg(all(feature = "display-uc8253", crust_shipping))]
        return Self(unsafe {
            crate::ui_plan::files::xp_font_files_begin(current().resources.font_owner.get().cast())
        });
        #[cfg(not(all(feature = "display-uc8253", crust_shipping)))]
        Self(false)
    }
}
impl Drop for Fonts {
    fn drop(&mut self) {
        #[cfg(all(feature = "display-uc8253", crust_shipping))]
        if self.0 {
            unsafe {
                crate::ui_plan::files::xp_font_files_cancel(
                    current().resources.font_owner.get().cast(),
                )
            }
        }
    }
}
pub(super) unsafe fn render(screen: &Screen) -> bool {
    let popup = screen.widget.get().cast();
    if (current().epub.popup_active)(popup) != 0 {
        #[cfg(all(feature = "display-uc8253", crust_shipping))]
        {
            let frame = &*screen.frame.get();
            let slot = frame.slot.get().cast();
            if option_popup::current_source() == slot
                && frame.receipt.is_some_and(|(key, n, hash)| {
                    screen.lock().with(|m| m.current(key)) && frame.signature(n) == hash
                })
            {
                return option_popup::file_options(slot, popup);
            }
        }
        #[cfg(not(feature = "band-only"))]
        return option_popup::file_plain(popup);
        #[cfg(feature = "band-only")]
        return false;
    }
    present(
        &mut *screen.frame.get(),
        &mut *screen.shelf.get(),
        screen.lock(),
        &mut *screen.snapshot.get(),
    )
}
#[inline(never)]
fn present(frame: &mut Frame, shelf: &mut Shelf, mut lock: Locked, staging: &mut State) -> bool {
    let fonts = Fonts::begin();
    let mut target = Target::new(frame);
    row_presenter::present_with_snapshot(
        &mut lock,
        &mut target,
        |state| {
            *staging = *state;
            &*staging
        },
        |snapshot, target| {
            let previous = frame.receipt.take().filter(|r| {
                Some(r.0) == snapshot.previous
                    && target.source() == Some(r.0.source)
                    && frame.signature(r.1) == r.2
            });
            frame.cuts.reset(
                generation(fonts.0),
                previous.map_or(&[], |r| &frame.commands[..r.1]),
            );
            target.forget(target.serial);
            let count = frame.build(snapshot.state, shelf, false, fonts.0)?;
            target.prepare(frame, count)?;
            let header = frame.header.get_mut();
            frame
                .hits
                .header(&header.controls[..header.count as usize])?;
            frame.receipt = Some((snapshot.key(target.serial), count, frame.signature(count)));
            Ok(Prepared {
                source: target.serial,
                hits: &frame.hits,
                feedback: &frame.window.feedback,
            })
        },
        |s, gate, snapshot, f| {
            if s.active_tab != snapshot.active_tab {
                return gate.publish(false);
            }
            s.nav_mut().publish(&f.list, snapshot.nav().pending_scroll);
            gate.publish(true)
        },
        |s, gate, wait| {
            s.last_repeat = 0;
            if wait {
                gate.reject_until_input()
            } else {
                gate.reject()
            }
        },
    )
    .inspect_err(|failure| {
        if let row_presenter::Failure::Rejected(error) = failure {
            let message: &[u8] = match error {
                Error::Capacity => b"Library page rejected: capacity exhausted",
                Error::Invalid => b"Library page rejected: invalid scene",
                Error::StaleResource => b"Library page rejected: stale resource",
            };
            log_at(1, message);
        }
    })
    .is_ok()
}

#[cfg(all(feature = "display-uc8253", crust_shipping))]
pub(in crate::app) struct Navigation {
    state: State,
    query: Text,
}
#[cfg(all(feature = "display-uc8253", crust_shipping))]
impl Navigation {
    #[inline(never)]
    pub(in crate::app) fn replay(&mut self, delivery: &mut Rebuild<'_>) -> bool {
        let Some(mut visit) = (unsafe {
            application::stable_owner::allocate(|p: *mut Replay| {
                (&raw mut (*p).shelf).write(Default::default());
                Frame::init(&raw mut (*p).frame);
                (physical().init)((&raw mut (*p).file).cast());
            })
        }) else {
            return false;
        };
        mem::swap(&mut visit.shelf.query, &mut self.query);
        let ok = visit.prepare(self.state, delivery);
        mem::swap(&mut visit.shelf.query, &mut self.query);
        ok
    }
}
#[cfg(all(feature = "display-uc8253", crust_shipping))]
struct Replay {
    shelf: Shelf,
    frame: Frame,
    file: MaybeUninit<[usize; 4]>,
}
#[cfg(all(feature = "display-uc8253", crust_shipping))]
impl Replay {
    #[inline(never)]
    fn prepare(&mut self, state: State, delivery: &mut Rebuild<'_>) -> bool {
        let s = &mut self.shelf;
        if !unsafe {
            xp_library_list_open(
                &mut s.index,
                self.file.as_mut_ptr().cast(),
                false,
                false,
                false,
            )
        } || !s.resolve(&state)
            || !s.matches(&state, true)
            || (state.collapsed != 0 && !s.groups(&state, true))
        {
            return false;
        }
        let Ok(n) = self.frame.build(&state, s, true, false) else {
            return false;
        };
        self.frame.lend();
        let labels = unsafe { self.frame.labels.assume_init_ref() };
        unsafe { delivery.record(&self.frame.commands[..n], labels) }
    }
}
#[cfg(all(feature = "display-uc8253", crust_shipping))]
impl Drop for Replay {
    fn drop(&mut self) {
        self.shelf.close();
        unsafe { (physical().destroy)(self.file.as_mut_ptr().cast()) }
    }
}
