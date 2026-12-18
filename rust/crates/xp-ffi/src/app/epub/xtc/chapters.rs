//! The parent remains on the application stack while its chapter rows
//! are borrowed. Only the selected page crosses the pop boundary.
extern crate alloc;
use super::*;
use alloc::boxed::Box;
use core::{
    cell::{Cell, UnsafeCell},
    ptr,
};
use xp_ui::{
    ffi::SceneView,
    model::{self, EffectKind, ListState},
    runtime::SceneGate,
    scene::{Arena, Command, Interaction, Refresh, Scene},
    xtc,
};

struct List {
    state: ListState,
    gate: SceneGate,
    build: usize,
    published: usize,
}

#[repr(C)]
struct Frame {
    owner: *const Chapters,
    label: unsafe extern "C" fn(&Chapters, u32) -> *const u8,
    publish: unsafe extern "C" fn(&Chapters),
    cacheable: unsafe extern "C" fn(&Chapters, u32) -> bool,
    commands: UnsafeCell<[Command; 78]>,
    hits: [UnsafeCell<[Interaction; 32]>; 2],
    hints: [*const u8; 4],
}
#[cfg(target_pointer_width = "32")]
const _: () = assert!(core::mem::size_of::<Frame>() <= 4096);

pub(in crate::app) struct Chapters {
    rows: *const XpXtcChapterRow,
    count: u16,
    list: ModelCell<List>,
    frame: OnceCell<Box<Frame>>,
    result: Cell<Option<u32>>,
    next: Cell<ListState>,
    scroll: Cell<i32>,
    hits: Cell<usize>,
}

impl Session {
    pub(super) fn open_chapters(&self, app: &App, book: &Book, touch: bool) {
        let _guard = app.render_lock();
        let rows = unsafe { book.chapters() };
        if rows.is_empty() {
            return;
        }
        if touch {
            unsafe { (app.runtime.touch_feedback)(0) };
        }
        let state = xtc::chapter_selection(rows, self.page());
        let Some(owner) = (unsafe {
            stable_owner::allocate(|p: *mut Chapters| {
                p.write(Chapters {
                    rows: rows.as_ptr(),
                    count: rows.len() as u16,
                    list: ModelCell::new(
                        List {
                            state,
                            gate: SceneGate::default(),
                            build: 0,
                            published: 0,
                        },
                        app.runtime,
                    ),
                    frame: OnceCell::new(),
                    result: Cell::new(None),
                    next: Cell::new(ListState::default()),
                    scroll: Cell::new(0),
                    hits: Cell::new(0),
                })
            })
        }) else {
            return;
        };
        app.input.borrow_mut().reset();
        app.navigation
            .queue(Transition::Push(Owner::XtcChapters(owner.into())));
    }
}

struct Fonts(&'static wire::Resources);
impl model::Metrics for Fonts {
    fn width(&mut self, font: i32, text: &[u8], style: u8) -> i32 {
        unsafe { self.0.text_width(wire::Text::from_bytes(text), font, style) }
    }
    fn line_height(&mut self, font: i32) -> i32 {
        unsafe { self.0.line_height(font) }
    }
}
impl xtc::Texts for Chapters {
    fn text(&self, h: u32) -> &[u8] {
        let label = unsafe { self.label(h) };
        if label.is_null() {
            return &[];
        }
        unsafe { core::ffi::CStr::from_ptr(label.cast()).to_bytes() }
    }
}
impl Chapters {
    fn rows(&self) -> &[XpXtcChapterRow] {
        unsafe { core::slice::from_raw_parts(self.rows, usize::from(self.count)) }
    }
    unsafe extern "C" fn cacheable(&self, h: u32) -> bool {
        self.rows()
            .get(h.wrapping_sub(1) as usize)
            .is_some_and(|row| row.name_len != 0)
    }
    unsafe extern "C" fn label(&self, h: u32) -> *const u8 {
        let id = match h {
            xtc::TITLE => STR_SELECT_CHAPTER,
            xtc::EMPTY => STR_NO_CHAPTERS,
            h if (xtc::FOOTER..xtc::FOOTER + 4).contains(&h) => {
                return self.frame.get().unwrap().hints[(h - xtc::FOOTER) as usize]
            }
            h if h > 0 && h <= self.count.into() => {
                let row = &self.rows()[h as usize - 1];
                if row.name_len != 0 {
                    return row.name;
                }
                STR_UNNAMED
            }
            _ => return ptr::null(),
        };
        app::app().unwrap().resources.translate(id).data
    }
    pub(in crate::app) fn facts() -> wire::LegacyFacts {
        wire::LegacyFacts {
            kind: 255,
            reader: 0,
            remote_input: 0,
            prevent_sleep: 0,
            exclusive_storage: 0,
            skip_delay: 0,
            input_over_page: 0,
        }
    }
    pub(in crate::app) fn result(&self) -> Option<u32> {
        self.result.get()
    }

    // Keep the chapter arena setup off the shared activity and sleep stack.
    #[inline(never)]
    pub(in crate::app) fn enter(&self, app: &App) {
        activity(app, b"Entering activity: XtcReaderChapterSelection");
        let frame = unsafe {
            stable_owner::allocate(|p: *mut Frame| {
                // Both arrays contain only plain integer fields. Initialize in place.
                ptr::addr_of_mut!((*p).commands).write_bytes(0, 1);
                ptr::addr_of_mut!((*p).hits).write_bytes(0, 1);
                ptr::addr_of_mut!((*p).owner).write(self);
                ptr::addr_of_mut!((*p).label).write(Self::label);
                ptr::addr_of_mut!((*p).publish).write(Self::publish);
                ptr::addr_of_mut!((*p).cacheable).write(Self::cacheable);
                let mut hints = [STR_BACK, STR_SELECT, STR_DIR_UP, STR_DIR_DOWN]
                    .map(|id| app.resources.translate(id).data);
                (page::XP_XTC_PHYSICAL.chapters)(ptr::null_mut(), hints.as_mut_ptr());
                ptr::addr_of_mut!((*p).hints).write(hints);
            })
        };
        let Some(frame) = frame else {
            finish(app);
            return;
        };
        assert!(self.frame.set(frame).is_ok());
        app.request(false);
    }
    pub(in crate::app) fn exit(&self, app: &App) {
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        if let Some(frame) = self.frame.get() {
            unsafe {
                Self::bands(frame, ptr::null(), 0, ptr::null_mut());
            }
        }
        activity(app, b"Exiting activity: XtcReaderChapterSelection");
    }
    #[inline(never)]
    pub(in crate::app) fn input(&self, app: &App) {
        let Some(frame) = self.frame.get() else {
            return;
        };
        let mut input = MaybeUninit::uninit();
        let mut input = unsafe {
            app.epub.input_snapshot(input.as_mut_ptr());
            input.assume_init()
        };
        let mut cancel = false;
        let mut retry = false;
        let effect = self.list.with(|list| {
            if list.gate.needs_input() {
                let admission = list.gate.input(&input);
                retry = admission.retry;
                cancel = list.gate.failed() && input.released & model::BACK != 0;
                if admission.consume {
                    return None;
                }
            }
            if !list.state.interest(input.now_ms).due(&input) {
                return None;
            }
            if input.touch_flags & 7 != 0 && list.published != 0 {
                let hits = unsafe { &*frame.hits[list.build ^ 1].get() };
                let scene = Scene {
                    commands: &[],
                    text: &[],
                    interactions: &hits[..list.published],
                    refresh: Refresh::Fast,
                    generation: 1,
                };
                if let Some(hit) = scene.hit(input.touch_x, input.touch_y, 1) {
                    input.action = hit.action;
                    input.value = hit.value;
                }
            }
            Some(list.state.update(input, self.count.into(), true))
        });
        if retry {
            app.request(false);
        }
        if cancel {
            finish(app);
        }
        let Some(effect) = effect else { return };
        if self.list.with(|s| s.gate.failed()) {
            app.request(false);
            return;
        }
        let activate = effect.kind == EffectKind::Activate as u8;
        if input.action != 0 && input.touch_flags & model::TOUCH_RELEASED != 0 && activate {
            unsafe { (app.runtime.touch_feedback)(0) };
        }
        if effect.invalidate != 0 {
            app.request(false);
        }
        if effect.kind == EffectKind::Cancel as u8 {
            finish(app);
        }
        if activate {
            if let Some(row) = self.rows().get(effect.value as usize) {
                self.result.set(Some(row.start_page.into()));
                finish(app);
            }
        }
    }
    unsafe extern "C" fn publish(&self) {
        self.list.with(|list| {
            list.gate.publish(true);
            list.state.publish(&self.next.get(), self.scroll.get());
            list.build ^= 1;
            list.published = self.hits.get();
        });
    }

    #[cfg(all(feature = "display-uc8253", target_os = "none"))]
    unsafe fn bands(frame: &Frame, view: *const SceneView, bank: usize, cuts: *mut u8) -> bool {
        use app::scene::*;
        let installed = xp_native_simple_band_prepare(
            SimpleScreen::XtcChapters,
            cuts,
            bank,
            view,
            ptr::null(),
            ptr::from_ref(frame).cast_mut().cast(),
        );
        if installed.is_null() {
            return false;
        }
        (app::app().unwrap().resources.refresh)(Refresh::Fast as u8);
        xp_native_simple_band_release(installed);
        true
    }

    #[inline(never)]
    pub(in crate::app) fn render(&self) -> bool {
        let Some(frame) = self.frame.get() else {
            return false;
        };
        let (snapshot, bank, rejected) = self
            .list
            .with(|list| (list.state, list.build, list.gate.failed()));
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        let bands = {
            use super::super::render_resources::physical::{Physical, Query};
            app::app().unwrap().epub.query(Query::UsesBandPath) != 0
        };
        #[cfg(not(all(feature = "display-uc8253", target_os = "none")))]
        let bands = false;
        let ok = (!bands || !rejected) && unsafe { self.draw(frame, snapshot, bank, bands) };
        if !ok {
            self.list.with(|list| {
                if bands {
                    list.gate.reject_until_input();
                } else {
                    list.gate.reject();
                }
                list.published = 0;
                list.state.last_repeat = 0;
            });
        }
        ok
    }

    unsafe fn draw(&self, frame: &Frame, snapshot: ListState, bank: usize, _bands: bool) -> bool {
        // XpChapterCuts stores only measured text lengths, never text.
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        let mut cuts = [0u32; 16];
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        if _bands {
            Self::bands(frame, ptr::null(), bank, cuts.as_mut_ptr().cast());
        }
        let mut layout = xtc::Layout::default();
        (page::XP_XTC_PHYSICAL.chapters)(&mut layout, ptr::null_mut());
        let app = app::app().unwrap();
        let book = xtc::Book {
            count: self.count,
            present: true,
            generation: 1,
        };
        let commands = &mut *frame.commands.get();
        let hits = &mut *frame.hits[bank].get();
        let Ok(mut arena) = Arena::new(commands, &mut [], hits) else {
            return false;
        };
        let Ok(next) = xtc::view(
            &mut arena,
            snapshot,
            layout,
            book,
            &mut Fonts(app.resources),
            self,
        ) else {
            return false;
        };
        let Ok(scene) = arena.finish(Refresh::Fast, 1) else {
            return false;
        };
        self.scroll.set(snapshot.pending_scroll);
        self.hits.set(scene.interactions.len());
        self.next.set(next);
        let view = SceneView {
            commands: scene.commands.as_ptr(),
            text: ptr::null(),
            interactions: scene.interactions.as_ptr(),
            generation: 1,
            command_count: scene.commands.len() as u16,
            text_len: 0,
            interaction_count: scene.interactions.len() as u16,
            refresh: Refresh::Fast as u8,
            reserved: 0,
        };
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        if _bands {
            return Self::bands(frame, &view, bank, cuts.as_mut_ptr().cast());
        }
        #[cfg(not(feature = "band-only"))]
        return (page::XP_XTC_PHYSICAL.list)(&view, ptr::from_ref(frame).cast_mut().cast());
        #[cfg(feature = "band-only")]
        false
    }
}
