// SAFETY(unsafe_code): The synchronous host lends its own model and command memory and frees every successful allocation with its original layout.
use core::ffi::CStr;
use crust_app::{
    settings::section::Section,
    settings_widgets::root::{Frame, Model, Root},
};
use std::{
    alloc::{alloc_zeroed, dealloc, Layout as Allocation},
    cell::{Cell, RefCell},
    rc::Rc,
};
use xp_ui::{
    model::{self, Input},
    scene::{Command, Rect, Refresh, Scene},
    settings::{root::*, view::Layout},
};

thread_local! {
    static FAIL: Cell<bool> = const { Cell::new(false) };
    static ALLOCATIONS: RefCell<Vec<(bool, usize)>> = const { RefCell::new(Vec::new()) };
}
struct Heap;
unsafe impl Memory for Heap {
    fn allocate(l: Allocation) -> *mut u8 {
        ALLOCATIONS.with(|a| a.borrow_mut().push((true, l.size())));
        if let Some(interrupt) = admission::ALLOCATING.take() {
            interrupt();
        }
        if FAIL.with(|f| f.replace(false)) {
            std::ptr::null_mut()
        } else {
            unsafe { alloc_zeroed(l) }
        }
    }
    unsafe fn release(p: *mut u8, l: Allocation) {
        ALLOCATIONS.with(|a| a.borrow_mut().push((false, l.size())));
        unsafe { dealloc(p, l) };
    }
}
#[derive(Default)]
struct Facts {
    locked: Cell<bool>,
    home: Cell<u32>,
    reload: Cell<u32>,
    updates: Cell<u32>,
    haptics: Cell<u32>,
    refreshes: Cell<u32>,
    fail_paint: Cell<bool>,
    language: Cell<bool>,
    touch: Cell<bool>,
    sections: RefCell<Vec<Section>>,
    logs: RefCell<Vec<Log>>,
    commands: RefCell<Vec<Command>>,
    labels: RefCell<Vec<Vec<u8>>>,
    during_paint: RefCell<Option<Box<dyn Fn()>>>,
}
struct Platform(Rc<Facts>);
unsafe impl Host for Platform {
    type Memory = Heap;
    fn lock(&self) -> impl Drop + '_ {
        struct Guard<'a>(&'a Cell<bool>);
        impl Drop for Guard<'_> {
            fn drop(&mut self) {
                assert!(self.0.replace(false));
            }
        }
        assert!(!self.0.locked.replace(true));
        Guard(&self.0.locked)
    }
    fn translate(&self, _: u16) -> &'static CStr {
        if self.0.language.get() {
            c"Changed"
        } else {
            c"Setting"
        }
    }
    fn layout(&self, l: &mut Layout) {
        *l = Layout::default();
        l.list.screen = Rect {
            x: 0,
            y: 0,
            w: 528,
            h: 792,
        };
        l.list.area = l.list.screen;
        l.safe = l.list.screen;
        l.list.row_height = 48;
        l.header_height = 40;
        l.hints_height = 40;
        l.touch = self.0.touch.get().into();
    }
    fn width(&self, text: &CStr, _: i32, _: u8) -> i32 {
        text.to_bytes().len() as i32 * 8
    }
    fn height(&self, _: &CStr, _: i32, _: u8, _: u8, _: i16) -> i32 {
        20
    }
    fn line(&self, _: i32) -> i32 {
        20
    }
    type Painted<'a> = ();
    fn paint<'a>(
        &self,
        scene: &'a Scene<'_>,
        arena: &'a Commands<Self::Memory>,
        labels: &[&'static CStr; 6],
        resources: &mut impl Resources,
    ) -> Option<Self::Painted<'a>> {
        assert_eq!(arena.pointer().cast_const(), scene.commands.as_ptr());
        assert_eq!(labels.len(), 6);
        assert!(!self.0.locked.get());
        if self.0.fail_paint.replace(false) {
            return None;
        }
        *self.0.commands.borrow_mut() = scene.commands.to_vec();
        self.0.labels.borrow_mut().clear();
        for c in scene.commands {
            if c.resource != 0 {
                assert!(resources.valid(c.resource, c.generation));
                resources.paint(c, c.rect);
            }
        }
        if let Some(f) = self.0.during_paint.borrow_mut().take() {
            f();
        }
        Some(())
    }
    fn text(&self, _: &Command, _: Rect, text: &CStr) {
        self.0.labels.borrow_mut().push(text.to_bytes().to_vec());
    }
    fn chrome(&self, _: &Command, _: Rect, _: &CStr, _: u8) {}
    fn footer(&self) {}
    fn refresh(&self, _: Refresh) {
        self.0.refreshes.set(self.0.refreshes.get() + 1);
    }
    fn request_update(&self) {
        self.0.updates.set(self.0.updates.get() + 1);
    }
    fn haptic(&self) {
        self.0.haptics.set(self.0.haptics.get() + 1);
    }
    fn home(&self) {
        self.0.home.set(self.0.home.get() + 1);
    }
    fn theme_reload(&self) {
        self.0.reload.set(self.0.reload.get() + 1);
    }
    fn log(&self, log: Log) {
        self.0.logs.borrow_mut().push(log);
    }
}

struct Shell {
    platform: Platform,
    model: RefCell<Model>,
    commands: RefCell<Commands<Heap>>,
}
impl Root for Shell {
    type Services = Platform;
    fn host(&self) -> &Platform {
        &self.platform
    }
    fn model<R>(&self, f: impl FnOnce(&mut Model) -> R) -> R {
        let _guard = self.platform.lock();
        f(&mut self.model.borrow_mut())
    }
    fn open_section(&self, section: Section) {
        // A rejected child is never adopted.
        self.platform.0.sections.borrow_mut().push(section);
    }
}
impl Shell {
    fn enter(&self) -> bool {
        Root::enter(self, &mut self.commands.borrow_mut())
    }
    fn exit(&self) {
        Root::exit(self, &mut self.commands.borrow_mut())
    }
    fn render(&self) -> bool {
        let mut commands = self.commands.borrow_mut();
        let mut frame = Frame {
            snapshot: Default::default(),
            next: Default::default(),
            hits: Default::default(),
            layout: Default::default(),
            labels: [c""; 6],
        };
        let Some(out) = self.prepare(&mut frame, &mut commands) else {
            return false;
        };
        self.present(&frame, &commands, out)
    }
}
fn setup(section: u8) -> (Rc<Shell>, Rc<Facts>) {
    FAIL.set(false);
    ALLOCATIONS.with(|v| v.borrow_mut().clear());
    let facts = Rc::new(Facts::default());
    let owner = Rc::new(Shell {
        platform: Platform(facts.clone()),
        model: RefCell::new(Model::new(section).unwrap()),
        commands: RefCell::new(Commands::new()),
    });
    (owner, facts)
}
#[test]
fn pending_network_is_deferred_and_failed_child_keeps_selection() {
    let (root, f) = setup(5);
    assert!(root.enter());
    assert!(f.sections.borrow().is_empty());
    root.input(Input::default());
    assert_eq!(&*f.sections.borrow(), &[Section::Network]);
    assert_eq!(root.selected(), 5);
    root.input(Input::default());
    assert_eq!(f.sections.borrow().len(), 1);
    root.exit();
}
#[test]
fn all_six_initial_sections_and_end_have_native_meaning() {
    for section in 0..=6 {
        let (root, f) = setup(section);
        root.enter();
        root.input(Input::default());
        assert_eq!(f.sections.borrow().len(), usize::from(section < 6));
        if let Some(which) = Section::from_byte(section) {
            assert_eq!(*f.sections.borrow(), [which]);
            root.input(Input {
                released: model::CONFIRM,
                ..Input::default()
            });
            assert_eq!(*f.sections.borrow(), [which, which]);
            root.returned();
            assert!(!root.ready());
            assert!(root.render());
            assert_eq!(root.selected(), i32::from(section));
        }
        root.exit();
    }
    assert!(Model::new(7).is_none());
}
#[test]
fn entry_allocation_failure_goes_home_then_exit_reloads_once() {
    let (root, f) = setup(6);
    FAIL.with(|v| v.set(true));
    assert!(!root.enter());
    assert_eq!(f.home.get(), 1);
    assert_eq!(&*f.logs.borrow(), &[Log::Enter, Log::Arena(1024)]);
    root.exit();
    root.exit();
    assert_eq!(f.reload.get(), 1);
    assert_eq!(f.logs.borrow().last(), Some(&Log::Exit));
}
#[test]
fn return_rebuilds_translation_and_invalidates_old_hits() {
    let (root, f) = setup(6);
    root.enter();
    assert!(root.render());
    assert!(root.ready());
    assert!(f.labels.borrow().iter().any(|v| v == b"Setting"));
    f.language.set(true);
    root.returned();
    assert!(!root.ready());
    assert!(root.render());
    assert!(f.labels.borrow().iter().any(|v| v == b"Changed"));
    assert!(!f.labels.borrow().iter().any(|v| v == b"Setting"));
    root.exit();
}
#[test]
fn failed_paint_suppresses_held_release_until_new_gesture() {
    let (root, f) = setup(6);
    root.enter();
    f.fail_paint.set(true);
    assert!(!root.render());
    assert!(!root.ready());
    assert_eq!(f.refreshes.get(), 0);
    assert_eq!(*f.logs.borrow(), [Log::Enter, Log::Paint]);
    root.input(Input {
        held: model::CONFIRM,
        ..Input::default()
    });
    assert!(root.render());
    root.input(Input {
        released: model::CONFIRM,
        ..Input::default()
    });
    assert!(f.sections.borrow().is_empty());
    root.input(Input {
        pressed: model::CONFIRM,
        held: model::CONFIRM,
        ..Input::default()
    });
    root.input(Input {
        released: model::CONFIRM,
        ..Input::default()
    });
    assert_eq!(&*f.sections.borrow(), &[Section::General]);
    root.exit();
}
#[test]
fn stale_paint_does_not_publish_and_touch_has_one_haptic() {
    let (root, f) = setup(6);
    root.enter();
    f.touch.set(true);
    let during = Rc::downgrade(&root);
    *f.during_paint.borrow_mut() = Some(Box::new(move || during.upgrade().unwrap().returned()));
    assert!(root.render());
    assert!(!root.ready());
    assert!(root.render());
    assert!(root.ready());
    root.input(Input {
        touch_x: 40,
        touch_y: 50,
        touch_flags: model::TOUCH_PRESSED,
        ..Input::default()
    });
    root.input(Input {
        touch_x: 40,
        touch_y: 50,
        touch_flags: model::TOUCH_RELEASED,
        ..Input::default()
    });
    assert_eq!(f.haptics.get(), 1);
    assert_eq!(&*f.sections.borrow(), &[Section::General]);
    root.exit();
}
#[test]
fn repeated_visits_release_commands_and_reload_per_exit() {
    let (root, f) = setup(6);
    for _ in 0..3 {
        assert!(root.enter());
        assert!(root.render());
        root.input(Input {
            released: model::BACK,
            ..Input::default()
        });
        root.exit();
    }
    assert_eq!(f.home.get(), 3);
    assert_eq!(f.reload.get(), 3);
    let balance = ALLOCATIONS.with(|a| {
        a.borrow().iter().fold(0isize, |n, (new, b)| {
            n + if *new { *b as isize } else { -(*b as isize) }
        })
    });
    assert_eq!(balance, 0);
}

mod admission {
    //! Run the firmware adapter against the real Root policy and the host above.
    //! These schedules are synchronous. Stop at get(), before the adapter could
    //! form a reference to memory still borrowed by the interrupted task.
    use super::*;
    use std::cell::UnsafeCell;

    thread_local! {
        pub(super) static ALLOCATING: Cell<Option<Box<dyn FnOnce()>>> = const { Cell::new(None) };
        static UNPUBLISHED: Cell<bool> = const { Cell::new(false) };
        static WITHDRAWALS: Cell<u32> = const { Cell::new(0) };
    }

    struct Port<T> {
        value: UnsafeCell<T>,
        facts: Rc<Facts>,
        before_log: Cell<bool>,
    }

    impl<T> Port<T> {
        fn new(value: T, facts: &Rc<Facts>) -> Self {
            Self {
                value: UnsafeCell::new(value),
                facts: facts.clone(),
                before_log: Cell::new(false),
            }
        }

        fn get(&self) -> *mut T {
            assert!(!UNPUBLISHED.get(), "projected unpublished picture");
            // Log::Enter is the first instruction of the Root entry policy.
            // An earlier projection means commands were passed into that call.
            if self.facts.logs.borrow().is_empty() {
                self.before_log.set(true);
            }
            self.value.get()
        }
    }

    #[cfg(all(
        feature = "display-uc8253",
        crust_shipping,
        not(feature = "simple-band-compare")
    ))]
    mod scene {
        pub mod shown_list {
            pub fn withdraw<T>(_: *const T) {
                use super::super::WITHDRAWALS;
                WITHDRAWALS.set(WITHDRAWALS.get() + 1);
            }
        }
    }

    struct Settings {
        platform: Platform,
        model: RefCell<Model>,
        releases: Cell<u32>,
        published: RefCell<Option<Box<dyn FnOnce()>>>,
        frame: Port<Frame>,
        commands: Port<Commands<Heap>>,
    }

    mod adapter {
        use super::*;
        include!(concat!(env!("OUT_DIR"), "/settings_admission.rs"));
    }

    impl Root for Settings {
        type Services = Platform;

        fn host(&self) -> &Platform {
            &self.platform
        }

        fn open_section(&self, _: Section) {
            unreachable!()
        }

        fn model<R>(&self, f: impl FnOnce(&mut Model) -> R) -> R {
            let result = {
                let _guard = self.platform.lock();
                f(&mut self.model.borrow_mut())
            };
            // Entry releases the lock after reset, label installation and
            // publication, in that order. Interrupt on the third release.
            self.releases.set(self.releases.get() + 1);
            if self.releases.get() == 3 {
                if let Some(callback) = self.published.take() {
                    callback();
                }
            }
            result
        }
    }

    fn owner() -> Rc<Settings> {
        UNPUBLISHED.set(false);
        WITHDRAWALS.set(0);
        FAIL.set(false);
        let facts = Rc::new(Facts::default());
        let frame = Frame {
            snapshot: Default::default(),
            next: Default::default(),
            hits: Default::default(),
            layout: Default::default(),
            labels: [c""; 6],
        };
        Rc::new(Settings {
            model: RefCell::new(Model::new(0).unwrap()),
            releases: Cell::new(0),
            published: RefCell::new(None),
            frame: Port::new(frame, &facts),
            commands: Port::new(Commands::new(), &facts),
            platform: Platform(facts),
        })
    }

    fn pending_redraw(root: &Settings) {
        UNPUBLISHED.set(true);
        assert!(!adapter::render(root));
        UNPUBLISHED.set(false);
        assert_eq!(WITHDRAWALS.get(), 0);
        assert_eq!(root.platform.0.refreshes.get(), 0);
    }

    fn first_picture(root: &Settings) {
        assert!(adapter::render(root));
        assert_eq!(root.platform.0.refreshes.get(), 1);
        assert!(root.ready());
        #[cfg(all(
            feature = "display-uc8253",
            crust_shipping,
            not(feature = "simple-band-compare")
        ))]
        assert_eq!(WITHDRAWALS.get(), 1);
    }

    #[test]
    #[should_panic(expected = "projected unpublished picture")]
    fn pending_before_entry() {
        pending_redraw(&owner());
    }

    #[test]
    #[should_panic(expected = "projected unpublished picture")]
    fn pending_during_reserve() {
        let root = owner();
        let interrupted = Rc::clone(&root);
        ALLOCATING.set(Some(Box::new(move || pending_redraw(&interrupted))));
        adapter::enter(&root);
        assert!(ALLOCATING.take().is_none());
        assert_eq!(root.platform.0.updates.get(), 1);
        first_picture(&root);
    }

    #[test]
    #[should_panic(expected = "entry still owns commands")]
    fn render_after_publication_before_entry_returns() {
        let root = owner();
        let interrupted = Rc::downgrade(&root);
        root.published.replace(Some(Box::new(move || {
            let root = interrupted.upgrade().unwrap();
            assert!(!root.commands.before_log.get(), "entry still owns commands");
            first_picture(&root);
        })));
        adapter::enter(&root);
        assert!(root.published.borrow().is_none());
        assert_eq!(root.platform.0.refreshes.get(), 1);
    }

    #[test]
    #[should_panic(expected = "projected unpublished picture")]
    fn failed_entry_returns_home() {
        let root = owner();
        FAIL.set(true);
        adapter::enter(&root);
        assert_eq!(root.platform.0.home.get(), 1);
        assert_eq!(root.platform.0.updates.get(), 0);
        pending_redraw(&root);
    }

    #[test]
    fn ordinary_first_render() {
        let root = owner();
        adapter::enter(&root);
        first_picture(&root);
    }
}
