//! Run the shipping Shell::begin_download with a deterministic scheduler.
//! Download runs until it blocks or the renderer starts during the GET.
use std::cell::{Cell, RefCell, UnsafeCell};
mod app {
    use super::*;

    mod abi {
        pub const OPDS: u8 = 1;
    }
    enum Event {
        BeginDownload,
    }
    #[derive(PartialEq)]
    enum Command {
        Redraw,
    }
    struct S;
    impl S {
        const APP_KIND: u8 = abi::OPDS;
    }

    struct Visit<'a>(&'a Cell<bool>);
    impl Drop for Visit<'_> {
        fn drop(&mut self) {
            self.0.set(false);
        }
    }

    #[derive(Default)]
    struct Status(Cell<bool>);
    impl Status {
        fn assign(&self, title: &[u8]) -> Result<(), ()> {
            assert_eq!(title, b"Oracle");
            self.0.get().then_some(()).ok_or(())
        }
    }

    #[derive(Default)]
    struct Shell {
        visiting: Cell<bool>,
        status: Status,
        cancel: UnsafeCell<bool>,
        home_after_cancel: Cell<bool>,
        pending: Cell<bool>,
        events: RefCell<Vec<&'static str>>,
    }

    impl Shell {
        fn visit(&self) -> Visit<'_> {
            assert!(!self.visiting.replace(true));
            Visit(&self.visiting)
        }
        fn transition(&self, _: Event) -> Command {
            Command::Redraw
        }
        fn texts(&self) -> &Self {
            self
        }
        fn request(&self, immediate: bool) {
            assert!(immediate);
            assert!(!self.pending.replace(true));
        }
        fn paint(&self, status: &'static str) {
            assert!(!self.visiting.get(), "render needs the visit lock");
            assert!(self.pending.replace(false));
            self.events.borrow_mut().push(status);
        }
        fn request_and_wait(&self) {
            self.request(true);
            self.paint("Oracle");
        }
    }

    include!("begin_download.rs");

    #[test]
    fn first_paint_precedes_download_lock() {
        let shell = Shell::default();
        shell.status.0.set(true);
        assert!(shell.begin_download(b"Oracle"));
        shell.events.borrow_mut().extend(["download lock", "GET"]);
        // If the first paint is pending, the renderer snapshots Oracle during
        // GET. Sign-in ends before it can take a second snapshot.
        let busy = shell.pending.get();
        if busy {
            shell.paint("Oracle");
        }
        shell.events.borrow_mut().push("401");
        shell.request(true);
        shell.paint(if busy { "Oracle" } else { "Signing in…" });
        assert_eq!(
            *shell.events.borrow(),
            ["Oracle", "download lock", "GET", "401", "Signing in…"]
        );
    }

    #[test]
    fn failed_title_copy_returns_without_waiting() {
        let shell = Shell::default();
        assert!(!shell.begin_download(b"Oracle"));
        assert!(shell.pending.get());
        assert!(shell.events.borrow().is_empty());
    }
}
