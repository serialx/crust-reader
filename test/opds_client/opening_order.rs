//! The render task takes the count before it locks and reads the current target.
//! Model those two steps separately (ActivityManager::renderTaskLoop).
mod app {
    use std::cell::{Cell, RefCell};

    const LOADING: u8 = 3;
    const STR_LOADING: u16 = 1;
    const STR_MEMORY_ERROR: u16 = 2;

    #[derive(Clone, Copy, Debug, Default)]
    enum Schedule {
        #[default]
        Early,
        Delayed,
        Taken,
    }

    #[derive(Default)]
    struct Shell {
        schedule: Schedule,
        visiting: Cell<bool>,
        model: Model,
        status: Status,
        pending: Cell<u32>,
        taken: Cell<u32>,
        sent: Cell<u32>,
        completed: Cell<u32>,
        waiting: Cell<bool>,
        details: Cell<bool>,
        laid_out: Cell<bool>,
        events: RefCell<Vec<&'static str>>,
    }

    #[derive(Default)]
    struct Model {
        state: State,
    }
    #[derive(Default)]
    struct State;
    impl Model {
        fn with(&self, f: impl FnOnce(&Self)) {
            f(self)
        }
    }
    impl State {
        fn set_mode(&self, mode: u8) {
            assert_eq!(mode, LOADING);
        }
    }

    #[derive(Default)]
    struct Status {
        refuse: bool,
    }
    impl Status {
        fn assign(&self, text: &[u8]) -> Result<(), ()> {
            assert_eq!(text, b"Loading");
            if self.refuse {
                Err(())
            } else {
                Ok(())
            }
        }
    }

    struct Visit<'a>(&'a Shell);
    impl Drop for Visit<'_> {
        fn drop(&mut self) {
            self.0.visiting.set(false);
            self.0.event("release visit");
        }
    }

    #[derive(Default)]
    struct Book {
        self_href: &'static str,
        cover_href: &'static str,
    }

    struct Opds;
    impl Opds {
        fn release(&self, shell: &Shell) {
            shell.event("release rows");
        }
        fn fetch(&self, shell: &Shell) {
            shell.event("browse");
        }
    }

    impl Shell {
        fn event(&self, name: &'static str) {
            self.events.borrow_mut().push(name);
        }
        fn visit(&self) -> Visit<'_> {
            assert!(!self.visiting.replace(true));
            self.event("visit");
            Visit(self)
        }
        fn texts(&self) -> &Self {
            self
        }
        fn translate(&self, id: u16) -> &'static std::ffi::CStr {
            assert_eq!(id, STR_LOADING);
            assert!(self.visiting.get());
            self.event("loading");
            c"Loading"
        }
        fn fail(&self, id: u16, _: &[u8]) {
            assert_eq!(id, STR_MEMORY_ERROR);
            self.event("memory error");
        }
        fn close_routing(&self, _: bool) {}
        fn release_font_caches(&self) {
            self.event("release fonts");
        }
        fn notify(&self) {
            self.sent.set(self.sent.get() + 1);
            self.pending.set(self.pending.get() + 1);
        }
        fn request(&self, immediate: bool) {
            assert!(immediate && !self.visiting.get());
            self.event("notify");
            self.notify();
            match self.schedule {
                Schedule::Early => self.render(),
                Schedule::Taken => self.take(),
                Schedule::Delayed => {}
            }
        }
        fn take(&self) {
            assert_eq!(self.taken.get(), 0);
            self.taken.set(self.pending.replace(0));
            assert_ne!(self.taken.get(), 0);
            self.event("take");
        }
        fn render(&self) {
            if self.taken.get() == 0 {
                self.take();
            }
            assert!(!self.visiting.get());
            self.event("render lock");
            if !self.details.get() {
                self.event("transfer Loading");
            } else if !self.laid_out.get() {
                self.event("measure Details");
            } else {
                self.event("transfer Details");
            }
            self.completed
                .set(self.completed.get() + self.taken.replace(0));
            if self.waiting.replace(false) {
                self.event("ack");
            }
            self.event("unlock");
        }
        fn request_and_wait(&self) {
            assert!(!self.visiting.get() && !self.waiting.replace(true));
            self.event("register");
            self.request(true);
            if self.waiting.get() {
                self.event("loop blocked");
                self.render();
            }
            assert!(!self.waiting.get());
        }
        fn push(&self) {
            assert!(!self.waiting.get());
            self.event("publish Details");
            self.details.set(true);
            self.notify();
            self.render();
            // A deferred entrance request can be taken before layout runs.
            if self.pending.get() != 0 {
                self.render();
            }
            self.event("layout");
            self.laid_out.set(true);
            self.notify();
            self.render();
            while self.pending.get() != 0 {
                self.render();
            }
        }
    }
    include!("opening.rs");

    #[test]
    fn loading_before_details() {
        for schedule in [Schedule::Early, Schedule::Delayed, Schedule::Taken] {
            for pending in [false, true] {
                let shell = Shell {
                    schedule,
                    ..Shell::default()
                };
                if pending {
                    shell.notify();
                }
                Opds.open(&shell, Book::default());
                let events = shell.events.borrow();
                println!("{schedule:?} pending={pending} {events:?}");
                let mut expected = vec!["visit", "loading", "release visit", "register", "notify"];
                if matches!(schedule, Schedule::Delayed) {
                    expected.push("loop blocked");
                }
                expected.push("take");
                if matches!(schedule, Schedule::Taken) {
                    expected.push("loop blocked");
                }
                expected.extend([
                    "render lock",
                    "transfer Loading",
                    "ack",
                    "unlock",
                    "release rows",
                    "release fonts",
                    "publish Details",
                    "take",
                    "render lock",
                    "measure Details",
                    "unlock",
                    "layout",
                    "take",
                    "render lock",
                    "transfer Details",
                    "unlock",
                ]);
                assert_eq!(*events, expected);
                assert_eq!(shell.sent.get(), 3 + u32::from(pending));
                assert_eq!(shell.completed.get(), shell.sent.get());
            }
        }
    }

    #[test]
    fn either_fetch_can_overlap_the_paint() {
        for (self_href, cover_href) in [("self", ""), ("", "cover"), ("self", "cover")] {
            let shell = Shell {
                schedule: Schedule::Delayed,
                ..Shell::default()
            };
            Opds.open(
                &shell,
                Book {
                    self_href,
                    cover_href,
                },
            );
            let events = shell.events.borrow();
            assert_eq!(
                &events[..7],
                [
                    "visit",
                    "loading",
                    "release visit",
                    "notify",
                    "release rows",
                    "release fonts",
                    "publish Details"
                ]
            );
            assert!(!events.contains(&"register"));
            assert_eq!((shell.sent.get(), shell.completed.get()), (3, 3));
        }
    }

    #[test]
    fn failed_copy_requests_once_without_waiting() {
        let shell = Shell {
            schedule: Schedule::Delayed,
            status: Status { refuse: true },
            ..Shell::default()
        };
        Opds.open(&shell, Book::default());
        assert_eq!(
            *shell.events.borrow(),
            [
                "visit",
                "loading",
                "release visit",
                "notify",
                "memory error"
            ]
        );
        assert_eq!((shell.sent.get(), shell.completed.get()), (1, 0));
    }

    #[test]
    fn back_starts_browsing_without_waiting() {
        let shell = Shell {
            schedule: Schedule::Delayed,
            ..Shell::default()
        };
        Opds.start(&shell);
        assert_eq!(
            *shell.events.borrow(),
            [
                "release rows",
                "visit",
                "loading",
                "release visit",
                "notify",
                "browse"
            ]
        );
        assert_eq!((shell.sent.get(), shell.completed.get()), (1, 0));
    }
}
