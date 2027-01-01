// Observe the device popup branch and child return with a synchronous card.
use std::cell::{Cell, RefCell, UnsafeCell};

#[derive(Debug, Copy, Clone, PartialEq)]
enum Action {
    Open,
    Delete,
    Rename,
}
#[derive(Default)]
struct Card;
struct App(RefCell<Vec<&'static str>>, Cell<bool>);
impl App {
    fn render_lock(&self) -> Guard<'_> {
        assert!(!self.1.replace(true));
        self.0.borrow_mut().push("lock");
        Guard(self)
    }
    fn request(&self, immediate: bool) {
        assert!(!self.1.get() && !immediate);
        self.0.borrow_mut().push("refresh");
    }
}
struct Guard<'a>(&'a App);
impl Drop for Guard<'_> {
    fn drop(&mut self) {
        assert!(self.0 .1.replace(false));
        self.0 .0.borrow_mut().push("unlock");
    }
}
struct Visit<'a> {
    pending: &'a App,
    scratch: Option<Box<u8>>,
}
impl Visit<'_> {
    fn activate(&self) {}
    fn choose(&self, _: &&Card, action: Action) -> Action {
        assert!(self.pending.1.get());
        action
    }
    fn apply(&mut self, _: &&Card, _: ()) {
        assert!(self.pending.1.get());
        self.pending.0.borrow_mut().push("reload");
    }
}
type ActivityResult = bool;
fn complete(app: &mut &App, _: Option<&mut u8>, _: &&Card, success: bool) -> Option<()> {
    assert!(!app.1.get());
    app.0.borrow_mut().push("complete");
    success.then_some(())
}
struct Display;
impl Display {
    fn forget_before_load(&self, _: ()) {}
    fn forget(&self) {}
}
struct Response {
    changed: u8,
}
struct Screen<'a> {
    display: Display,
    visit: UnsafeCell<Visit<'a>>,
    chosen: Cell<i32>,
}
impl<'a> Screen<'a> {
    fn raw(&self) -> *mut Visit<'a> {
        self.visit.get()
    }
    fn route(&self, app: &App, action: Action) {
        assert!(!app.1.get());
        app.0.borrow_mut().push(match action {
            Action::Open => "open",
            Action::Delete => "delete",
            Action::Rename => "rename",
        });
    }
    fn popup(&self, app: &App, input_response: Response) {
        // POPUP
    }
    // RETURNED
}

fn main() {
    let app = App(RefCell::default(), Cell::new(false));
    let screen = Screen {
        display: Display,
        visit: UnsafeCell::new(Visit {
            pending: &app,
            scratch: None,
        }),
        chosen: Cell::new(-1),
    };
    for (choice, name) in [(0, "open"), (1, "delete"), (2, "rename")] {
        screen.chosen.set(choice);
        screen.popup(&app, Response { changed: 1 });
        assert_eq!(app.0.take(), ["lock", "unlock", name, "refresh"]);
        screen.popup(&app, Response { changed: 1 });
        assert_eq!(app.0.take(), ["refresh"]);
    }
    screen.returned(&app, false);
    assert_eq!(app.0.take(), ["complete"]);
    screen.returned(&app, true);
    assert_eq!(
        app.0.take(),
        ["complete", "lock", "reload", "unlock", "refresh"]
    );
}
