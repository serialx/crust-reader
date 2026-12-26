//! Remap and layout selection share a fixed row bank. A model snapshot is
//! copied into the bank under RenderLock and stays live through replay.
use super::*;
use crate::app::{
    epub::manual_sync::paint::metrics,
    settings::{painted::Frame, PaintedList},
};
use xp_ui::{
    keyboard::LAYOUT_CODES,
    runtime::Publication,
    settings::buttons::{Change, Choice},
};

const FRONT_FIELDS: [At; 4] = [
    at::frontButtonBack,
    at::frontButtonConfirm,
    at::frontButtonLeft,
    at::frontButtonRight,
];
pub(super) fn layouts() -> u16 {
    unsafe {
        record()
            .field(at::keyboardLayouts)
            .cast::<u16>()
            .read_unaligned()
    }
}

struct Model {
    nav: Navigation,
    choice: Choice,
}

struct Paint {
    frame: Frame,
    list: PaintedList,
    rows: [list::DataRow; LAYOUT_CODES.len()],
    captions: crate::app::settings::RemapCaptions,
}

struct Child {
    app: &'static App,
    fields: physical::Buttons,
    remap: bool,
    model: ModelCell<Model>,
    commands: UnsafeCell<Commands<NativeMemory>>,
    paint: UnsafeCell<Paint>,
    ready: AtomicBool,
}

#[inline(never)]
pub(super) fn create(
    app: &'static App,
    fields: physical::Buttons,
    fonts: [i32; 3],
    choice: Choice,
) -> Option<Owner> {
    unsafe {
        Owner::session(|p: *mut Child| {
            ptr::addr_of_mut!((*p).app).write(app);
            ptr::addr_of_mut!((*p).fields).write(fields);
            ptr::addr_of_mut!((*p).remap).write(matches!(choice, Choice::Remap(_)));
            ModelCell::initialize(ptr::addr_of_mut!((*p).model), app.runtime, |m| {
                ptr::addr_of_mut!((*m).choice).write(choice);
                ptr::addr_of_mut!((*m).nav).write(Navigation::default());
            });
            ptr::addr_of_mut!((*p).commands).write(UnsafeCell::new(Commands::new()));
            ptr::addr_of_mut!((*p).paint).write_bytes(0, 1);
            let captions = &mut (*(*p).paint.get()).captions;
            captions.fonts = fonts;
            captions.theme = fields.theme;
            captions.padding = fields.padding;
            ptr::addr_of_mut!((*p).ready).write(AtomicBool::new(false));
        })
    }
}

impl Child {
    fn log(&self, msg: &[u8]) {
        unsafe {
            self.app
                .epub
                .log_line(0, abi::Text::from_bytes(b"ACT"), abi::Text::from_bytes(msg))
        }
    }
    fn back(&self) {
        self.app.input.borrow_mut().reset();
        self.app.navigation.queue(Transition::Pop);
    }
    fn forget(&self) {
        #[cfg(all(feature = "display-uc8253", target_os = "none"))]
        app::scene::shown_list::withdraw(self.commands.get());
    }
    #[inline(never)]
    unsafe fn build(&self) -> bool {
        let paint = &mut *self.paint.get();
        let frame = &mut paint.frame;
        let choice = self.model.with(|m| {
            frame.snapshot = m.nav.state;
            m.choice
        });
        let host = NativeHost { app: self.app };
        let label = |id| host.translate(id).as_ptr();
        let list = &mut paint.list;
        let kind = match choice {
            Choice::Layouts(s) => {
                list.title = label(STR_KEYBOARD_LAYOUTS);
                list.count = LAYOUT_CODES.len() as u16;
                for (i, code) in LAYOUT_CODES.iter().enumerate() {
                    let locked = s.locked(i as u8);
                    paint.rows[i] = list::DataRow {
                        label: xp_core::i18n::language_name(xp_core::i18n::language_from_code(
                            code,
                        )),
                        toggle: (!locked).into(),
                        checked: ((s.mask >> i) & 1) as u8,
                        value: if locked {
                            label(STR_DEFAULT_VALUE)
                        } else {
                            ptr::null()
                        },
                        ..Default::default()
                    };
                }
                LAYOUTS
            }
            Choice::Remap(s) => {
                list.title = label(STR_REMAP_FRONT_BUTTONS);
                list.count = 4;
                let roles = [STR_BACK, STR_CONFIRM, STR_DIR_LEFT, STR_DIR_RIGHT].map(label);
                let hardware = [
                    STR_HW_BACK_LABEL,
                    STR_HW_CONFIRM_LABEL,
                    STR_HW_LEFT_LABEL,
                    STR_HW_RIGHT_LABEL,
                ];
                for (i, &button) in s.mapping.iter().enumerate() {
                    paint.rows[i] = list::DataRow {
                        label: roles[i],
                        value: label(
                            hardware
                                .get(button as usize)
                                .copied()
                                .unwrap_or(STR_UNASSIGNED),
                        ),
                        ..Default::default()
                    };
                }
                list.footer = self.fields.order.map(|button| {
                    s.mapping
                        .iter()
                        .position(|&b| b == button)
                        .map_or(c"-".as_ptr(), |i| roles[i])
                });
                paint.captions.labels = [
                    STR_REMAP_PROMPT,
                    STR_ALREADY_ASSIGNED,
                    STR_REMAP_RESET_HINT,
                    STR_REMAP_CANCEL_HINT,
                ]
                .map(label);
                list.remap_captions = &paint.captions;
                list.remap_error = s.error;
                REMAP
            }
        };
        list.rows = paint.rows.as_ptr();
        let Some(prepared) =
            frame.prepare(self.app, list, &mut *self.commands.get(), kind, STR_SELECT)
        else {
            return false;
        };
        if self.model.with(|m| {
            m.nav
                .publish(&frame.next, frame.snapshot.pending_scroll, frame.hits)
        }) != Publication::Current
        {
            self.app.request(false);
        }
        prepared.finish(self.app, true);
        true
    }
}

impl Session for Child {
    fn facts(&self) -> abi::LegacyFacts {
        abi::LegacyFacts {
            kind: u8::MAX,
            ..unsafe { core::mem::zeroed() }
        }
    }
    fn enter(&self, _: &App) {
        self.log(if self.remap {
            b"Entering activity: ButtonRemap"
        } else {
            b"Entering activity: KeyboardLayouts"
        });
        if !unsafe { (*self.commands.get()).reserve(if self.remap { 24 } else { 48 }) } {
            return self.back();
        }
        self.ready.store(true, Ordering::Release);
        self.app.request(false);
    }
    #[inline(never)]
    fn input(&self, app: &App, input: Input) {
        // Like the native wizard, sample the debounced front edges only after
        // any in-flight paint has finished. Never poll GPIO a second time.
        let _lock = self.remap.then(|| app.render_lock());
        let front = if self.remap {
            i32::from(app.snapshot(true, true, false).front_pressed)
        } else {
            -1
        };
        match self
            .model
            .with(|m| m.choice.input(&mut m.nav, input, front))
        {
            Change::Idle => {}
            Change::Back => self.back(),
            Change::Repaint { haptic } => {
                if haptic {
                    unsafe { (app.runtime.touch_feedback)(0) }
                }
                app.request(false);
            }
            Change::Assign(mapping) => {
                for (dst, value) in FRONT_FIELDS.into_iter().zip(mapping) {
                    record().set(dst, value)
                }
                crate::settings::save::save();
                self.back();
            }
        }
    }
    fn render(&self, _: &mut abi::RenderToken) -> bool {
        if self.ready.load(Ordering::Acquire) {
            self.forget();
            if !unsafe { metrics(self.app, true, || self.build()) } {
                self.model
                    .with(|m| m.nav.reject(cfg!(feature = "band-only")));
            }
        }
        true
    }
    fn exit(&self) {
        self.ready.store(false, Ordering::Release);
        unsafe {
            if let Some(mask) = self.model.with(|m| m.choice.save_on_exit(layouts())) {
                record()
                    .field(at::keyboardLayouts)
                    .cast::<u16>()
                    .write_unaligned(mask);
                crate::settings::save::save();
            }
            self.forget();
            (*self.commands.get()).clear();
        }
        self.log(if self.remap {
            b"Exiting activity: ButtonRemap"
        } else {
            b"Exiting activity: KeyboardLayouts"
        });
    }
    fn take_result(&self) -> ActivityResult {
        ActivityResult::SectionComplete
    }
    fn returned(&self, _: &App, _: ActivityResult) {}
    fn failed_push(&self) {}
}

#[cfg(feature = "serial-control")]
impl app::ControlScreen for Child {
    fn control_screen(&self) -> app::session_name::Screen {
        use app::session_name::Screen;
        if self.remap {
            Screen::ButtonRemap
        } else {
            Screen::KeyboardLayouts
        }
    }
}
