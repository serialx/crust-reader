// The probe compiles the production entry and update methods with a controlled
// index and counts notifications before the render task can combine them.
use std::cell::{Cell, UnsafeCell};
use std::sync::Mutex;

#[derive(Default, Clone, Copy)]
struct State {
    opened_only: u8,
    degraded: u8,
    suppress_confirm: u8,
    suppress_back: u8,
}
#[derive(Default)]
struct Model {
    state: State,
}
#[derive(Default)]
struct Locked<T>(Mutex<T>);
impl<T> Locked<T> {
    fn with<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        f(&mut self.0.lock().unwrap())
    }
}

#[derive(Default)]
struct Signals {
    requested: bool,
}
struct Runtime {
    notify_render: unsafe fn(),
}
struct App {
    signals: Locked<Signals>,
    resources: Resources,
    runtime: Runtime,
}
static NOTIFICATIONS: Mutex<usize> = Mutex::new(0);
fn current() -> &'static App {
    static APP: App = App {
        signals: Locked(Mutex::new(Signals { requested: false })),
        resources: Resources,
        runtime: Runtime {
            notify_render: || *NOTIFICATIONS.lock().unwrap() += 1,
        },
    };
    &APP
}
fn app() -> Option<&'static App> {
    Some(current())
}
impl App {
    fn render_lock(&self) {}
    // APP_METHODS
}

fn log(_: &[u8]) {}
struct Resources;
impl Resources {
    fn line_height(&self, _: u8) -> i16 {
        16
    }
}
mod paint {
    pub struct Font {
        pub body_font: u8,
    }
    pub struct Theme {
        pub theme: Font,
    }
    pub fn theme() -> Theme {
        Theme {
            theme: Font { body_font: 0 },
        }
    }
}
mod application {
    pub mod buttons {
        pub const BACK: u8 = 0;
        pub const CONFIRM: u8 = 1;

        pub fn held(key: u8) -> bool {
            key == CONFIRM
        }
    }
}
struct Physical {
    enter: unsafe fn(i16) -> bool,
}
fn physical() -> Physical {
    Physical { enter: |_| false }
}

#[derive(Default)]
struct Header {
    flags: u8,
}
#[derive(Default)]
struct Index {
    file: *mut u8,
    header: Header,
}
#[derive(Default)]
struct Shelf {
    index: Index,
}
impl Shelf {
    fn resolve(&self, _: &State) {}
}
#[derive(Default)]
struct Screen {
    shelf: UnsafeCell<Shelf>,
    model: Locked<Model>,
    warm: bool,
    popups: Cell<usize>,
}
impl Screen {
    fn lock(&self) -> &Locked<Model> {
        &self.model
    }
    fn open(&self, _: &mut Shelf, entry: bool) -> bool {
        assert!(entry);
        self.warm
    }
    fn rebuild(&self, _: &mut Shelf) -> bool {
        self.popups.set(self.popups.get() + 1);
        true
    }
    fn commit(&self, _: &Shelf, state: State) {
        self.model.with(|m| m.state = state);
    }
    // SCREEN_METHODS
}

fn notifications() -> usize {
    current().flush_update();
    std::mem::take(&mut *NOTIFICATIONS.lock().unwrap())
}

fn main() {
    let mut counts = Vec::new();
    for warm in [true, false] {
        let screen = Screen {
            warm,
            ..Default::default()
        };
        screen.enter(current());
        assert_eq!(screen.popups.get(), usize::from(!warm));
        assert_eq!(screen.lock().with(|m| m.state.suppress_confirm), 1);
        counts.push(notifications());
    }
    // A successful retry calls finish in a later pass with no entry paint pending.
    Screen::default().finish(&mut Shelf::default());
    counts.push(notifications());
    assert_eq!(counts, [1, 1, 1], "warm entry, rebuild entry, later retry");
}
