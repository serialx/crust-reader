// SAFETY(unsafe_code): The probe links the two card owners to tracing C++ HAL functions.
// The driver links the actual storage owner and both acquisition policies.
#![allow(dead_code, unused_imports)]
mod library {
    // Only the Library summary declaration takes a pointer to this opaque type.
    pub mod builder;
    pub mod card;
    pub mod next;
}
mod app {
    pub mod stable_owner;
    pub mod files {
        use super::stable_owner::allocate;
        pub mod device;
        pub mod storage;
        use storage::{File, Storage};

        pub fn invalid_open() {
            let card = &device::Card::default();
            assert!(card.open(c"/invalid").is_none());
            assert!(card.open(c"/").is_some());
        }

        pub fn exhaustion() {
            let card = device::Card::default();
            let mut first = card.open(c"/first").unwrap();
            let mut second = card.open(c"/second").unwrap();
            let entry = first.next().unwrap();
            assert!(second.next().is_none());
            drop(entry);
            assert!(second.next().is_some());
        }

        pub fn scan(i: i32) {
            let card = &device::Card::default();
            let probe = card.open(c"/");
            let mut scratch = [0; 500];
            let rows = storage::Rows::scan(&card, c"/deep", i == 7, &mut scratch);
            println!(
                "rows {:?}",
                rows.map(|r| (0..r.len())
                    .map(|j| r.get(j).unwrap().to_vec())
                    .collect::<Vec<_>>())
            );
            if let Some(mut root) = probe {
                let one = root.sibling().unwrap();
                let two = root.sibling().unwrap();
                assert!(root.sibling().is_none());
                drop(one);
                assert!(root.sibling().is_some());
                drop(two);
            }
            card.rmdir(c"/old");
        }
        pub fn sort(lines: &[std::ffi::CString]) {
            storage::check(&&device::Card::default(), lines)
        }
    }
}

fn contracts() {
    dispatch::check();
    use library::{card::Card, next};
    scenario(0);
    for i in [9, 10] {
        scenario(i);
        let mut labels: next::Names = Default::default();
        let count = next::read_labels(c"/books", c"!", &mut labels);
        let actual: Vec<_> = labels.iter().flatten().map(|l| l.text()).collect();
        let mut expected = vec![c"02", c"10"];
        if i == 10 {
            expected.insert(0, c".hidden");
        }
        assert_eq!(actual, expected);
        assert_eq!(count as usize, actual.len());
    }
    scenario(11);
    app::files::invalid_open();
    scenario(12);
    let ten = Card::<10>::new();
    assert!(!ten.open(c"/invalid").valid());
    assert!(!ten.read_open(b"/invalid\0").valid());
    assert!(!ten.write_open(b"/invalid\0").valid());
    assert!(ten.open(c"/books").valid());
    scenario(13);
    let two = Card::<2>::new();
    assert!(!two.open(c"/invalid").valid());
    assert!(two.open(c"/books").valid());
    scenario(14);
    library::builder::mark_dirty();
    assert!(library::builder::dirty());
    scenario(15);
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("contracts") {
        return contracts();
    }
    if std::env::args().nth(1).as_deref() == Some("exhaustion") {
        scenario(0);
        app::files::exhaustion();
        return scenario(8);
    }
    use std::io::BufRead;
    for i in 0..8 {
        scenario(i);
        app::files::scan(i);
        let card = library::card::Card::<2>::new();
        let dir = card.open(c"/books");
        if dir.valid() {
            dir.rewind();
            let f = dir.next();
            assert!(!dir.next().valid());
            f.name(&mut [0; 512]);
            println!("{} {} {}", f.directory(), f.size(), f.time());
            drop(f);
            let mut read = card.read_open(b"/.crosspoint/library.idx\0");
            println!("read {} {}", read.at(0, &mut [0; 64]), read.close());
            println!("remove {}", card.remove(b"/.crosspoint/library.stage\0"));
        }
    }
    scenario(8);
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        let names: Vec<_> = line
            .split_whitespace()
            .map(|s| std::ffi::CString::new(s).unwrap())
            .collect();
        app::files::sort(&names);
    }
    assert!(heapCases() != 0);
}

// The production methods come from dispatch.py. This single-threaded probe
// owns a live visit and exposes no reference during the failed-push call.
#[path = "../../rust/crates/crust-app/src/book_path.rs"]
mod book_path;
mod dispatch {
    use super::app::stable_owner::StableOwner;
    use super::book_path::Destination;
    use std::cell::{Cell, RefCell};

    struct Visit {
        pending: Option<()>,
    }
    impl Visit {
        // @device clear
    }
    struct Screen {
        visit: StableOwner<Visit>,
    }
    impl Screen {
        // @device raw
        // @device refused
    }

    thread_local! {
        static LOG: RefCell<Vec<&'static str>> = RefCell::default();
        static REFUSE: Cell<bool> = const { Cell::new(false) };
    }
    fn record(event: &'static str) {
        LOG.with_borrow_mut(|log| log.push(event));
    }
    struct Guard;
    impl Drop for Guard {
        fn drop(&mut self) {
            record("unlock");
        }
    }
    struct App {
        resources: (),
    }
    fn app() -> &'static App {
        &App { resources: () }
    }
    impl App {
        fn render_lock(&self) -> Guard {
            record("lock");
            Guard
        }
        fn request(&self, immediate: bool) {
            assert!(!immediate);
            record("request");
        }
    }
    struct Target;
    impl Target {
        // @device requeue
    }

    // Isolate the Metrics adapter from the device glyph service. The fixture
    // measures one unit per byte and accepts only the expected two words.
    type View<'a> = &'a [u8];
    struct Display {
        scratch: std::cell::UnsafeCell<[u8; 512]>,
    }
    struct Fonts {
        icons: bool,
        display: Display,
    }
    impl Fonts {
        // @device icons
        // @device split
        fn resolve<'a>(&self, v: View<'a>, h: u32, _: Option<()>, _: &mut [u8; 512]) -> Option<&'a [u8]> {
            (h == 1).then_some(v)
        }
    }
    struct Cuts;
    impl Cuts {
        // @device cuts
    }
    #[derive(Default)]
    struct Text(Vec<u8>);
    enum Error {
        Capacity,
    }
    impl Text {
        fn assign(&mut self, text: &[u8]) -> Result<(), Error> {
            self.0 = text.to_vec();
            Ok(())
        }
        fn bytes(&self) -> &[u8] {
            &self.0
        }
    }
    enum Measure {
        Resources(()),
    }
    enum Wrap {
        Title,
    }
    struct Fit {
        services: Measure,
        font: i32,
        bold: bool,
        width: i32,
    }
    impl Fit {
        // @device wrap
        fn measure(&self, text: &[u8]) -> i32 {
            assert_eq!((self.font, self.bold), (42, true));
            text.len() as i32
        }
        fn next_line<'a>(&self, text: &'a [u8], _: Wrap) -> (&'a [u8], &'a [u8]) {
            assert_eq!((text, self.width), (&b"first last"[..], 5));
            (&text[..5], &text[6..])
        }
        fn truncate(&self, text: &[u8], out: &mut Text) -> Result<(), Error> {
            assert_eq!(text, b"last");
            out.assign(text)
        }
    }

    mod files {
        pub enum Launch<'a> {
            Books(&'a [u8]),
            PickFirmware,
        }
        pub mod device {
            use super::super::{record, REFUSE};
            use super::Launch;
            pub fn create(launch: Launch<'_>) -> Option<()> {
                match launch {
                    Launch::Books(b"/") => record("root"),
                    Launch::PickFirmware => record("picker"),
                    _ => panic!("wrong directory"),
                }
                (!REFUSE.get()).then_some(())
            }
        }
    }
    fn open_path(path: &[u8]) -> Option<()> {
        include!("destination.rs")
    }

    mod abi {
        pub const PICK_FIRMWARE: u8 = 1;
        pub const EVENT_OUT_OF_MEMORY: bool = false;
    }
    struct Input;
    impl Input {
        fn reset(&mut self) {
            record("reset");
        }
    }
    enum Transition {
        Push(()),
    }
    struct Navigation;
    impl Navigation {
        fn queue(&self, _: Transition) {
            record("push");
        }
    }
    struct EventApp {
        input: RefCell<Input>,
        navigation: Navigation,
    }
    fn event(app: &EventApp, kind: u8) -> bool {
        include!("event.rs")
    }

    pub fn check() {
        let screen = Screen {
            visit: Box::new(Visit { pending: Some(()) }).into(),
        };
        screen.failed_push();
        assert!(screen.visit.pending.is_none());
        Target.requeue();
        assert_eq!(LOG.take(), ["lock", "unlock", "request"]);

        for icons in [false, true] {
            let mut fonts = Fonts {
                icons,
                display: Display { scratch: std::cell::UnsafeCell::new([0; 512]) },
            };
            assert_eq!(fonts.icons(), icons);
            assert_eq!(fonts.split(b"first last", 1, 42, 1, 5), Some((5, 4)));
            assert_eq!(fonts.split(b"first last", 1, 42, 1, 10), None);
            assert_eq!(fonts.split(b"first last", 0, 42, 1, 5), None);
        }

        let shell = EventApp {
            input: RefCell::new(Input),
            navigation: Navigation,
        };
        assert!(open_path(b"").is_some());
        assert!(event(&shell, abi::PICK_FIRMWARE));
        assert_eq!(LOG.take(), ["root", "picker", "reset", "push"]);
        REFUSE.set(true);
        assert!(open_path(b"").is_none());
        assert!(!event(&shell, abi::PICK_FIRMWARE));
        assert_eq!(LOG.take(), ["root", "picker"]);
    }
}
