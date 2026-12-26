//! Each screen is shown, lent to a visitor, copied for sleep and forgotten.
use super::{Raw, Replay, Rows};
use crate::app::{
    dialog::{self, commands},
    keyboard::{self, Keyboard},
    popup::Facts,
    scene::{list::layers::Receipt, shown_list::Slot},
    startup::{
        self,
        replay::dialog::{begin, show, Device, Operands, Owner},
    },
    App, Detached, Leaves, Navigation, Resources, CURRENT, KEPT, KEYBOARD,
};
use crate::xp_ui::scene::{Command, Kind, Rect, Scene};
use crate::{outside, refresh, world, World, COUNTING, DENY, EVENTS, LIVE};
use std::ptr;

unsafe extern "C" fn facts(_: *mut Facts) {}
unsafe extern "C" fn refresh_list(kind: u8) {
    outside(|| refresh(&format!("list{kind}")));
}
unsafe extern "C" fn turn(orientation: u8) {
    world(|w| w.orientation = orientation);
}
static LEAVES: Leaves = Leaves { render_orientation: turn };
static RESOURCES: Resources = Resources {
    font_owner: crate::app::FontOwner,
    popup_facts: facts,
    refresh: refresh_list,
};
pub static APP: App = App { navigation: Navigation, epub: &LEAVES, resources: &RESOURCES };

/// The storage of an activity. It holds the bytes of the last screen.
type Storage = [u64; 64];
const USED: Storage = [0x7777_7777_7777_7777; 64];

fn events() -> Vec<String> {
    EVENTS.take()
}
fn reset() {
    assert_eq!(LIVE.get(), 0, "a block is still reserved");
    events();
    DENY.set(0);
    CURRENT.set(ptr::null());
    world(|w| *w = World::NEW);
}
unsafe fn counted<R>(f: impl FnOnce() -> R) -> R {
    COUNTING.set(true);
    let out = f();
    COUNTING.set(false);
    out
}
fn empty() -> Detached {
    Detached { flags: [false; 2], owner: ptr::null_mut(), operations: ptr::null() }
}
const HEIGHT: usize = 528;
type Pixels = Vec<u8>;
unsafe extern "C" fn read_rows(raw: Raw, rows: *mut Rows) {
    let rows = &*rows;
    outside(|| {
        let mut out = vec![0; 99 * HEIGHT];
        for y in (0..HEIGHT).step_by(80) {
            let n = 80.min(HEIGHT - y);
            assert!((rows.paint)(rows.owner, out[y * 99..].as_mut_ptr(), y as i32, n as i32));
        }
        *raw.cast::<Pixels>() = out;
    });
}
unsafe fn lend(replay: Replay, slot: Raw) -> Option<Pixels> {
    let mut pixels = Pixels::new();
    let context = ptr::from_mut(&mut pixels).cast();
    counted(|| replay(slot, Some(read_rows), context, ptr::null_mut(), false)).then_some(pixels)
}
unsafe fn copy(replay: Replay, slot: Raw) -> Option<Detached> {
    let mut rows = empty();
    let out = ptr::from_mut(&mut rows).cast();
    let copied = counted(|| replay(slot, None, ptr::null_mut(), out, true));
    assert_eq!(copied, !rows.operations.is_null());
    copied.then_some(rows)
}
unsafe fn pixels(rows: &Detached) -> Pixels {
    let mut out = Pixels::new();
    for y in (0..HEIGHT).step_by(80) {
        let n = 80.min(HEIGHT - y);
        let band = ((*rows.operations).band)(rows.owner, y as i32, n as i32);
        out.extend_from_slice(core::slice::from_raw_parts(band, n * 99));
    }
    out
}
unsafe fn receipt(slot: Raw) -> Receipt {
    (*slot.cast::<Slot>()).receipt
}

/// The rows of a visitor and of a copy for sleep are the shown picture. `leaves` are the events
/// that record it. `end` overwrites the activity, which the copy must survive.
unsafe fn repeats(replay: Replay, slot: Raw, leaves: &[&str], blocks: usize, end: impl FnOnce()) {
    let recorded = |all: Vec<String>| -> Vec<String> {
        all.into_iter().filter(|e| !e.starts_with("page") && !e.starts_with("copy")).collect()
    };
    events();
    let shown = lend(replay, slot).expect("no rows for a visitor");
    assert_eq!(recorded(events()), leaves);
    assert!(!counted(|| replay(slot, None, ptr::null_mut(), ptr::null_mut(), false)), "nobody asked");

    // Another picture in the receipt, or another screen.
    let own = receipt(slot);
    (*slot.cast::<Slot>()).receipt.digest ^= 1;
    assert!(lend(replay, slot).is_none() && copy(replay, slot).is_none(), "a changed picture");
    (*slot.cast::<Slot>()).receipt = own;
    let current = CURRENT.replace(ptr::from_ref(&KEEP).cast());
    let keyboard = KEYBOARD.take();
    assert!(copy(replay, slot).is_none() || current.is_null(), "a copy of another screen");
    CURRENT.set(current);
    KEYBOARD.set(keyboard);

    for denied in 1..=blocks {
        DENY.set(denied);
        assert!(copy(replay, slot).is_none(), "block {denied} of {blocks} is not needed");
        assert_eq!((LIVE.get(), DENY.get()), (0, 0));
    }
    DENY.set(blocks + 1);
    let mut rows = copy(replay, slot).expect("no copy");
    assert_eq!(DENY.replace(0), 1, "more than {blocks} blocks");
    let operations = &*rows.operations;
    assert!(pixels(&rows) == shown);
    end();
    CURRENT.set(ptr::null());
    counted(|| operations.release_pixels.expect("sleep cannot drop the pixels")(rows.owner));
    events();
    world(|w| w.orientation = 3);
    assert!(counted(|| operations.prepare.unwrap()(rows.owner)), "the copy reads the activity");
    assert_eq!(world(|w| w.orientation), 3);
    assert_eq!(recorded(events()), leaves);
    assert!(pixels(&rows) == shown);
    counted(|| (operations.release)(rows.owner));
    rows.operations = ptr::null();
    reset();
}
static KEEP: u8 = 0;

const REPORT: [&str; 11] = [
    "scope", "text1 Reason", "end", "scope", "header Crash 77%", "back0", "text0 Crash", "end", "clipped scope",
    "footer Back,,, mapped0", "end",
];
unsafe fn crash() {
    for bands in [7, 3] {
        let mut storage = USED;
        let slot: Raw = ptr::from_mut(&mut storage).cast();
        let mut reason = *b"Reason\0";
        world(|w| w.bands = bands);
        startup::show_crash(slot, reason.as_ptr());
        let mut expected = REPORT.map(String::from).to_vec();
        expected.insert(3, "status".into());
        expected.extend(["install", "refresh list1 window0", "detach", "publish"].map(String::from));
        expected.push(format!("Crash bands={bands}"));
        assert_eq!(events(), expected);
        // Even a part of the report is the picture of the panel.
        assert!(ptr::eq(CURRENT.get(), slot));
        if bands == 7 {
            let replay = replay_of(slot);
            // The report is built again for the copy, which stays one frozen picture.
            let shown = lend(replay, slot).unwrap();
            assert_eq!(events(), REPORT);
            let rows = copy(replay, slot).unwrap();
            assert!(pixels(&rows) == shown && (*rows.operations).release_pixels.is_none());
            reason[0] = b'?';
            assert!(pixels(&rows) == shown);
            counted(|| ((*rows.operations).release)(rows.owner));
            CURRENT.set(ptr::from_ref(&KEEP).cast());
            assert!(lend(replay, slot).is_none(), "a report that is not shown");
        }
        reset();
    }
}
unsafe fn replay_of(slot: Raw) -> Replay {
    let source = &*slot.cast::<crate::app::presentation_source::Source>();
    assert!(ptr::eq(source.owner, slot));
    source.replay
}

unsafe fn message() {
    let mut storage = USED;
    let slot = ptr::from_mut(&mut storage).cast::<[Command; 2]>();
    let mut text = *b"-Reading\0";
    text[1] = b'R';
    let command = |kind: Kind| Command { kind: kind as u8, ..Command::default() };
    let clear = Command { paint: 1, rect: Rect { x: 0, y: 0, w: 528, h: 792 }, ..command(Kind::Clear) };
    let rect = Rect { x: -3, y: 88, w: 0, h: 0 };
    let label = Command { rect, font: 17, style: 1, text_start: 1, text_len: 7, ..command(Kind::Text) };
    let commands = [clear, label];
    let present = |commands: &[Command], end: usize| {
        let scene = Scene { text: &text[..end], ..crate::app::scene::shown_list::scene(commands) };
        let Some(update) = counted(|| startup::replay::message(&APP, &scene, slot)) else {
            return false;
        };
        assert_eq!(receipt(slot.cast()).commands, 0, "a record before its end");
        refresh("list");
        counted(|| drop(update));
        true
    };
    // Each scene that the record cannot repeat.
    let other = Command { font: 16, ..label };
    assert!(!present(&commands[..1], 9) && !present(&[clear, other], 9) && !present(&commands, 8));
    assert_eq!(events(), [""; 0]);
    for bands in [3, 7] {
        world(|w| w.bands = bands);
        assert!(present(&commands, 9));
        let mut expected = vec!["scope", "text0 Reading", "end", "install", "refresh list window0", "detach"];
        expected.extend((bands == 7).then_some("publish"));
        let log = format!("FullScreenMessage bands={bands}");
        expected.push(&log);
        assert_eq!(events(), expected);
        assert_eq!(CURRENT.get().is_null(), bands != 7);
    }
    let replay = replay_of(slot.cast());
    // The live message has a text of its scene, the record has a handle. Both have one picture.
    let shown = ["scope", "text1 Reading", "end"];
    repeats(replay, slot.cast(), &shown, 8, || text.fill(b'?'));
}

struct Labels {
    texts: [[u8; 8]; 4],
    list: [*const u8; 4],
}
impl Labels {
    fn new() -> Box<Self> {
        let texts = [*b"Really?\0", *b"Red.epu\0", *b"Reject\0\0", *b"Right\0\0\0"];
        let mut own = Box::new(Self { texts, list: [ptr::null(); 4] });
        own.list = std::array::from_fn(|i| own.texts[i].as_ptr());
        own
    }
}
unsafe fn dialogs() {
    let texts = ["Really?", "Red.epu", "Reject", "Right"];
    for (kind, name, parent, hints) in [
        (Owner::Confirmation, "Dialog", None, "footer Back,Select,Up,Down mapped0"),
        (Owner::Interval, "Floating interval", Some("copy list again"), "footer Back,Select,-,+ mapped0"),
        (Owner::Percent, "Reader percent", Some("copy page"), "footer Back,Select,-,+ mapped0"),
    ] {
        let mut labels = Labels::new();
        let owner: Raw = ptr::from_mut(&mut labels.list).cast();
        let mut storage = USED;
        let slot: Raw = ptr::from_mut(&mut storage).cast();
        let mut scene_commands = commands(parent.is_none(), 1);
        let refuses = false;
        let below: Raw = ptr::from_ref(&refuses).cast_mut().cast();
        let scene = crate::app::scene::shown_list::scene(&scene_commands);
        let present = |parent: Raw| counted(|| show(slot, &scene, Operands { kind, owner, parent }));
        if parent.is_some() {
            assert!(present(ptr::null_mut()).is_none(), "a floating dialog without its parent");
            // The rows of the parent need one block. No other memory can hold them.
            DENY.set(1);
            assert!(present(below).is_none(), "a parent without its memory");
            assert_eq!((LIVE.get(), DENY.get(), events()), (0, 0, vec![]));
        }
        let update = present(below).unwrap();
        assert_eq!(receipt(slot).commands, 0, "a record before its end");
        refresh("chosen");
        counted(|| drop(update));
        let mut leaves = Vec::new();
        for (i, text) in texts.iter().enumerate() {
            leaves.extend(["scope".into(), format!("text{} {text}", i + 1), "end".into()]);
        }
        leaves.extend(["scope".into(), hints.into(), "end".to_string()]);
        let mut expected: Vec<String> = parent.map(String::from).into_iter().collect();
        expected.extend(leaves.clone());
        expected.extend(["install", "refresh chosen window0"].map(String::from));
        expected.extend(parent.map(|_| "page band".to_string()));
        expected.extend(["detach", "publish"].map(String::from));
        expected.push(format!("{name} bands=7"));
        // The parent stays until the panel has every row.
        expected.extend(parent.map(|_| "page released".to_string()));
        assert_eq!(events(), expected);

        let replay = replay_of(slot);
        let leaves: Vec<&str> = leaves.iter().map(String::as_str).collect();
        // The frame, its strip and plan, the commands, the leaves and three moved texts at least.
        repeats(replay, slot, &leaves, 11, || {
            labels.texts = [[b'?'; 8]; 4];
            scene_commands.fill(Command::default());
        });
        drop(labels);
    }
}

/// A new frame, another screen, and the question that stays while the library opens.
unsafe fn turns() {
    let mut labels = Labels::new();
    let owner: Raw = ptr::from_mut(&mut labels.list).cast();
    let mut storage = USED;
    let slot: Raw = ptr::from_mut(&mut storage).cast();
    let next = |retiring| counted(|| begin::<Device>(slot, retiring));
    let refuses = false;
    let parent: Raw = ptr::from_ref(&refuses).cast_mut().cast();
    let present = |kind, parent, selected| {
        let commands = commands(kind == Owner::Confirmation, selected);
        let scene = crate::app::scene::shown_list::scene(&commands);
        let update = counted(|| show(slot, &scene, Operands { kind, owner, parent })).unwrap();
        refresh("chosen");
        counted(|| drop(update));
        events();
    };
    // Another screen is the parent of the first frame. The same parent serves the next frame.
    CURRENT.set(parent);
    assert!(ptr::eq(next(None), parent));
    present(Owner::Interval, parent, 0);
    for retiring in [None, Some(1)] {
        CURRENT.set(slot);
        events();
        assert!(ptr::eq(next(retiring), parent) && CURRENT.get().is_null());
        assert_eq!(events(), ["forget"]);
    }
    // An answered question is kept with its painted row. Row 2 was never painted.
    for (retiring, kept) in [(None, false), (Some(2), false), (Some(0), true), (Some(1), true)] {
        let selected = u8::from(retiring == Some(1));
        present(Owner::Confirmation, ptr::null_mut(), selected);
        // Before the end the picture has the labels of the activity: the kept one uses translations.
        assert!(next(retiring).is_null() || kept);
        assert_eq!(events(), if kept { vec!["keep", "forget"] } else { vec!["forget"] });
        drop_kept();
        CURRENT.set(ptr::null());
    }
    for (denied, expected) in [(1, vec!["forget"]), (2, vec!["keep nothing", "forget"])] {
        present(Owner::Confirmation, ptr::null_mut(), 1);
        DENY.set(denied);
        next(Some(1));
        assert_eq!(events(), expected);
        assert_eq!((LIVE.get(), DENY.get()), (0, 0));
    }
    drop(labels);
    reset();

    // The library has overwritten the dialog. Only the title was copied.
    for selected in [0, 1] {
        let mut title = *b"Red.epu\0";
        let labels = [c"Delete?".as_ptr().cast(), title.as_ptr(), c"No".as_ptr().cast(), c"Yes".as_ptr().cast()];
        let owner: Raw = ptr::from_ref(&labels).cast_mut().cast();
        let frame = commands(true, selected);
        let scene = crate::app::scene::shown_list::scene(&frame);
        let facts = Operands { kind: Owner::Confirmation, owner, parent: ptr::null_mut() };
        let update = counted(|| show(slot, &scene, facts)).unwrap();
        refresh("chosen");
        counted(|| drop(update));
        let shown = lend(replay_of(slot), slot).unwrap();
        next(Some(selected));
        title.fill(b'?');
        slot.cast::<Storage>().write(USED);
        let kept = KEPT.get();
        world(|w| w.orientation = 2);
        events();
        let replay = replay_of(kept);
        assert!(lend(replay, kept).unwrap() == shown, "the kept question has changed");
        let texts = events();
        let wanted = ["text1 Delete?", "text2 Red.epu", "text3 No", "text4 Yes", "footer Back,Select,Up,Down mapped0"];
        assert_eq!(texts.iter().filter(|e| *e != "scope" && *e != "end").collect::<Vec<_>>(), wanted);
        assert_eq!(world(|w| w.orientation), 2);
        // Sleep gets one frozen picture.
        let rows = copy(replay, kept).unwrap();
        assert!(pixels(&rows) == shown);
        counted(|| ((*rows.operations).release)(rows.owner));
        drop_kept();
        reset();
    }
}
unsafe fn drop_kept() {
    #[repr(C)]
    struct Head(Raw, usize, *const crate::app::scene::kept::Operations);
    let kept = KEPT.replace(ptr::null_mut());
    if !kept.is_null() {
        counted(|| ((*(*kept.cast::<Head>()).2).destroy)(kept.cast()));
    }
}

unsafe fn keyboards() {
    let mut storage = USED;
    let slot: Raw = ptr::from_mut(&mut storage).cast();
    let mut keyboard = Keyboard { object: ptr::NonNull::new(slot).unwrap(), typed: b"Rust" };
    assert!(counted(|| keyboard::show(&APP, &keyboard, || {
        assert_eq!(receipt(slot).commands, 0, "a record before its end");
        refresh("chosen");
    })));
    let leaves = |first: bool| {
        let mut all = vec!["space8"];
        all.extend(first.then_some("status"));
        all.extend(["scope", "header Name 77%", "back1", "text0 Name", "end", "scope", "text0 Rust", "end", "clipped scope", "key", "key q", "end"]);
        all
    };
    let mut expected = leaves(true);
    expected.extend(["install", "window3 own0", "refresh chosen window1", "detach", "publish", "Keyboard bands=7"]);
    assert_eq!(events(), expected);
    let replay = replay_of(slot);
    // Home, or a new keyboard, is current now.
    assert!(copy(replay, slot).is_none());
    let mut other = USED;
    let new = Keyboard { object: ptr::NonNull::from(&mut other).cast(), typed: b"" };
    KEYBOARD.set(Some(ptr::NonNull::from(&new)));
    assert!(copy(replay, slot).is_none(), "the picture of another keyboard");
    KEYBOARD.set(Some(ptr::NonNull::from(&mut keyboard)));
    // The header recorder also owns a temporary frame during the copy.
    repeats(replay, slot, &leaves(false), 7, || {
        KEYBOARD.set(None);
        slot.cast::<Storage>().write(USED);
    });
}

pub fn run() {
    unsafe {
        crash();
        message();
        dialogs();
        turns();
        keyboards();
    }
    println!("Showed, lent, copied and forgot the crash report, the message, three dialogs and the keyboard");
}
