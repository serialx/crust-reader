//! The cases of frame.rs, inside the list module.
use super::layered::{self as frame, Installed, Published, Style, Underlay, Window};
use super::layers::{Receipt, Refusal};
use super::{Raw, Rows};
use crate::app::{popup::Facts, App, Leaves, Resources};
use crate::ui_plan::Recorder;
use crate::xp_ui::scene::{Command, Kind, Refresh, Scene};
use crate::{outside, refresh, world, World, COUNTING, DENY, EVENTS, LIVE};
use std::ffi::c_void;
use std::ptr;

unsafe extern "C" fn facts(_: *mut Facts) {}
unsafe extern "C" fn refresh_list(kind: u8) {
    outside(|| refresh(&format!("list{kind}")));
}
unsafe extern "C" fn refresh_popup(native: Raw) {
    assert_eq!(native as usize, 0x66);
    outside(|| refresh("popup"));
}
static LEAVES: Leaves = Leaves;
static RESOURCES: Resources = Resources { popup_facts: facts, refresh: refresh_list };
static APP: App = App { epub: &LEAVES, resources: &RESOURCES };
const CLEAR: Command = Command { kind: Kind::Clear as u8 };
const TEXT: Command = Command { kind: Kind::Text as u8 };
const LIST: &[Command] = &[CLEAR, TEXT];
const PLAIN: Style = Style { underlay: Underlay::Standard, invert: false };
static WIDGET: u8 = b'O';

/// PopupRequest as a caller lays it out.
#[repr(C)]
struct Popup {
    message: *const u8,
    bounds: *const [i32; 4],
    progress: i32,
    refresh: unsafe extern "C" fn(Raw),
    options: *const c_void,
}
const NONE: Popup = Popup {
    message: ptr::null(),
    bounds: ptr::null(),
    progress: 0,
    refresh: refresh_popup,
    options: ptr::null(),
};
const LABEL: Popup = Popup { message: c"A".as_ptr().cast(), ..NONE };

struct Visit<'a> {
    popups: &'a [Popup],
    /// The rows after each step, read by the visitor.
    rows: Vec<Vec<u8>>,
    results: Vec<bool>,
}
unsafe extern "C" fn visitor(raw: Raw, rows: *mut Rows) {
    let (visit, rows) = (&mut *raw.cast::<Visit<'_>>(), &*rows);
    assert!(rows.scratch.is_null());
    outside(|| {
        for popup in visit.popups {
            COUNTING.set(true);
            let shown = rows.popup.unwrap()(rows.owner, ptr::from_ref(popup).cast());
            COUNTING.set(false);
            visit.results.push(shown);
        }
        let mut out = vec![0; 99 * 528];
        for y in (0..528).step_by(80) {
            let n = 80.min(528 - y);
            COUNTING.set(true);
            let read = (rows.paint)(rows.owner, out[y * 99..].as_mut_ptr(), y as i32, n as i32);
            COUNTING.set(false);
            visit.results.push(read);
        }
        assert!(!(rows.paint)(rows.owner, out.as_mut_ptr(), -1, 1));
        visit.rows.push(out);
    });
}

unsafe fn counted<R>(f: impl FnOnce() -> R) -> R {
    COUNTING.set(true);
    let out = f();
    COUNTING.set(false);
    out
}
unsafe fn show(commands: &[Command]) -> Result<Option<Receipt>, Refusal> {
    let scene = Scene { commands };
    counted(|| frame::show(&APP, &scene, &Recorder, PLAIN, ptr::null_mut(), Refresh::Fast))
}
unsafe fn replay(
    commands: &[Command],
    style: Style,
    receipt: &mut Receipt,
    source: usize,
    visit: Option<&mut Visit<'_>>,
) -> Result<Option<Refusal>, Refusal> {
    let scene = Scene { commands };
    let published = Published { receipt, source: source as *const c_void, signature: 0, popups: true };
    counted(|| {
        let (visit, context) = match visit {
            Some(v) => (Some(visitor as _), ptr::from_mut(v).cast()),
            None => (None, ptr::null_mut()),
        };
        frame::replay(&APP, &scene, &Recorder, style, published, visit, context, 0x55 as Raw)
    })
}
unsafe fn prepare(window: Window) -> Result<Installed, Refusal> {
    let scene = Scene { commands: LIST };
    counted(|| frame::prepare(&APP, &scene, &Recorder, PLAIN, window, ptr::null_mut()))
}
fn visit(popups: &[Popup]) -> Visit<'_> {
    Visit { popups, rows: Vec::new(), results: Vec::new() }
}
fn events() -> Vec<String> {
    EVENTS.take()
}
fn reset() {
    assert_eq!(LIVE.get(), 0, "a block is still reserved");
    events();
    DENY.set(0);
    world(|w| *w = World::NEW);
}

/// Refuse each block of `f` in turn. Every run must release what it reserved.
unsafe fn refuse_each(blocks: usize, mut f: impl FnMut() -> Result<(), Refusal>) {
    for denied in 0..=blocks {
        reset();
        DENY.set(denied + 1);
        let result = f();
        let expected = if denied < blocks { Err(Refusal::Memory) } else { Ok(()) };
        assert_eq!(result, expected, "block {denied} of {blocks}");
        assert_eq!(DENY.get(), usize::from(denied == blocks), "another number of blocks");
        assert!(world(|w| w.source.is_null()), "the panel keeps a released source");
    }
    reset();
}

/// The same update in steps: a caller can refuse the refresh or keep a partial one.
unsafe fn in_steps(shown: &Receipt) {
    // Each kind of window, then what a popup above that list does.
    for (window, list, popup) in [
        (Window::None, None, "refresh popup window0"),
        (Window::Popups, Some("window1 own0"), "window5 own0"),
        (Window::List, Some("window2 own0"), "window5 own0"),
        (Window::ListOnly, Some("window2 own0"), "refresh popup window0"),
        (Window::Keyboard, Some("window3 own0"), "window5 own0"),
        (Window::ReaderMenu, Some("window4 own0"), "window5 own0"),
    ] {
        let installed = prepare(window).unwrap();
        let mut expected = vec!["install"];
        expected.extend(list);
        assert_eq!(events(), expected);
        refresh("chosen");
        let after = counted(|| installed.finish());
        // No plan means no window for the list itself.
        let own = u8::from(!matches!(window, Window::None | Window::Popups));
        assert_eq!(events(), [format!("refresh chosen window{own}"), "detach".into()]);
        assert!(after.complete && !after.receipt.partial() && after.bands == 7 && after.signature == 0);
        assert_eq!((after.receipt.digest, after.receipt.commands), (shown.digest, 2));
        let mut receipt = after.receipt;
        let popups = [LABEL];
        replay(LIST, PLAIN, &mut receipt, 9, Some(&mut visit(&popups))).unwrap();
        assert_eq!(events()[2], popup);
        assert_eq!(LIVE.get(), 0);
    }

    // The caller found a stale input. No picture was shown and nothing stays installed.
    let installed = prepare(Window::List).unwrap();
    counted(|| drop(installed));
    assert_eq!(events(), ["install", "window2 own0", "detach"]);
    reset();

    // The panel did not take every row. The receipt is still there for a caller that wants it.
    let installed = prepare(Window::None).unwrap();
    world(|w| w.bands = 3);
    refresh("chosen");
    let after = counted(|| installed.finish());
    assert!(!after.complete && after.bands == 3 && after.receipt.digest == shown.digest);
    reset();
    refuse_each(3, || prepare(Window::List).map(|installed| counted(|| drop(installed))));
    world(|w| w.refuse_source = true);
    assert_eq!(prepare(Window::List).err(), Some(Refusal::Display));
    assert_eq!(events(), ["install"]);
    reset();

    // Record first, add the popups later. The first step drops everything on a refusal.
    let mut receipt = *shown;
    let popups = [LABEL];
    replay(LIST, PLAIN, &mut receipt, 9, Some(&mut visit(&popups))).unwrap();
    let scene = Scene { commands: LIST };
    refuse_each(6, || {
        let again = counted(|| frame::reproduce(&APP, &scene, &Recorder, PLAIN, &receipt, 0))?;
        counted(|| again.give(&receipt, true, 0x55 as Raw))?;
        let (raw, operations) = world(|w| w.adopted);
        assert_eq!(((*operations).bytes.unwrap())(raw), 2 * 16 + 8 + 2 * size_of::<usize>());
        counted(|| ((*operations).release)(raw));
        Ok(())
    });
    world(|w| w.list = 0x12);
    assert_eq!(frame::reproduce(&APP, &scene, &Recorder, PLAIN, &receipt, 0).err(), Some(Refusal::Changed));
    reset();

    // Rows that take no popup.
    unsafe extern "C" fn plain(lent: Raw, rows: *mut Rows) {
        *lent.cast::<bool>() = (*rows).popup.is_none();
    }
    let mut lent = false;
    let published = Published { receipt: &mut receipt, source: ptr::null(), signature: 0, popups: false };
    let raw = ptr::from_mut(&mut lent).cast();
    counted(|| frame::replay(&APP, &scene, &Recorder, PLAIN, published, Some(plain), raw, ptr::null_mut())).unwrap();
    assert!(lent);

    // The X3 with a UC8279d compares pixels. An equal plan signature is enough for the list.
    world(|w| w.uc8279 = true);
    let installed = prepare(Window::ListOnly).unwrap();
    refresh("chosen");
    let after = counted(|| installed.finish());
    assert!(after.signature != 0 && after.receipt.digest != shown.digest);
    let mut wrong = after.receipt;
    wrong.digest ^= 1;
    let take = |receipt: &Receipt, signature| {
        counted(|| frame::reproduce(&APP, &scene, &Recorder, PLAIN, receipt, signature)).map(|a| counted(|| drop(a)))
    };
    assert_eq!(take(&after.receipt, 0), Ok(()));
    assert_eq!(take(&wrong, after.signature), Ok(()));
    assert_eq!(take(&wrong, after.signature ^ 1), Err(Refusal::Changed));
    assert_eq!(take(&wrong, 0), Err(Refusal::Changed));
    reset();
}

pub fn run() {
    unsafe {
        reset();
        let shown = show(LIST).unwrap().unwrap();
        assert_eq!(events(), ["install", "window2 own0", "refresh list3 window1", "detach"]);
        assert_eq!(shown.commands, 2);
        // The list uses the history of its screen.
        let mut history = crate::app::column_damage::History;
        let scene = Scene { commands: LIST };
        frame::show(&APP, &scene, &Recorder, PLAIN, &mut history, Refresh::Fast).unwrap();
        assert_eq!(events()[1], "window2 own1");

        // A popup with its progress is published. The next visitor reads the same rows.
        let bounds = [1, 2, 3, 4];
        let progress = Popup { bounds: &bounds, progress: 40, ..NONE };
        let options = Popup { options: (&raw const WIDGET).cast(), progress: 3, ..NONE };
        let steps = [LABEL, progress, options];
        let mut receipt = shown;
        let mut first = visit(&steps);
        assert_eq!(replay(LIST, PLAIN, &mut receipt, 9, Some(&mut first)), Ok(None));
        assert_eq!(first.results, [true; 10]);
        assert_eq!(receipt.count(), 2);
        let trace = events();
        let expected = [
            "over0 0", "install", "window5 own0", "refresh popup window1", "publish9", "Action popup bands=7",
            "over0 0", "install", "window5 own0", "refresh popup window1", "publish9", "Action popup bands=7",
            "over0 0", "install", "geometry", "refresh popup window0", "publish9", "Option popup bands=7",
            "detach",
        ];
        assert_eq!(trace, expected);
        let mut again = visit(&[]);
        assert_eq!(replay(LIST, PLAIN, &mut receipt, 9, Some(&mut again)), Ok(None));
        assert!(first.rows == again.rows);
        events();

        // The kept picture owns the texts and gives the same rows after its widget is gone.
        let mut kept = counted(|| frame::keep(receipt)).unwrap();
        assert_eq!(LIVE.get(), 1);
        assert_eq!(replay(LIST, PLAIN, &mut kept.receipt, 9, None), Ok(None));
        assert_eq!(events(), ["over0 0", "over0 0", "saved"]);
        counted(|| drop(kept));
        let (raw, operations) = world(|w| w.adopted);
        let operations = &*operations;
        assert!(operations.all_prepared && operations.prepare.is_none());
        // Three plans, one array and the strip stay with the frozen owner.
        assert_eq!(LIVE.get(), 6);
        assert_eq!((operations.bytes.unwrap())(raw), 3 * 16 + 8 + 3 * size_of::<usize>());
        for y in (0..528).step_by(80) {
            let n = 80.min(528 - y);
            let band = (operations.band)(raw, y as i32, n as i32);
            assert_eq!(band, (operations.scratch.unwrap())(raw).cast_const());
            assert!(*std::slice::from_raw_parts(band, n * 99) == first.rows[0][y * 99..][..n * 99]);
        }
        for (y, n) in [(-1, 1), (0, 0), (0, 81), (520, 9)] {
            assert!((operations.band)(raw, y, n).is_null());
        }
        counted(|| (operations.release)(raw));
        reset();

        // Each block in turn: frame, strip, plan. Then the popup and its array.
        refuse_each(3, || show(LIST).map(drop));
        let taken = |result: Result<Option<Refusal>, Refusal>| result.and_then(|last| last.map_or(Ok(()), Err));
        refuse_each(5, || {
            let mut receipt = shown;
            let popups = [LABEL];
            let mut steps = visit(&popups);
            let result = taken(replay(LIST, PLAIN, &mut receipt, 9, Some(&mut steps)));
            if result.is_err() {
                assert_eq!(receipt.count(), 0, "a refused popup is in the receipt");
                // The rows below stay readable, so the visitor also sees the refusal itself.
                assert!(steps.results.is_empty() || !steps.results[0]);
            }
            // The last read of the list succeeds after a refused popup.
            if steps.results.first() == Some(&false) { Err(Refusal::Memory) } else { result }
        });
        let with = {
            let mut receipt = shown;
            let popups = [LABEL];
            replay(LIST, PLAIN, &mut receipt, 9, Some(&mut visit(&popups))).unwrap();
            receipt
        };
        refuse_each(6, || {
            let mut receipt = with;
            taken(replay(LIST, PLAIN, &mut receipt, 9, None))?;
            let (raw, operations) = world(|w| w.adopted);
            counted(|| ((*operations).release)(raw));
            Ok(())
        });

        // The reason of each other refusal, before anything is lent.
        let cases: [(fn(&mut World), Refusal); 6] = [
            (|w| w.band_path = false, Refusal::Display),
            (|w| w.width = 800, Refusal::Stale),
            (|w| w.refuse_source = true, Refusal::Display),
            (|w| w.moves = true, Refusal::Stale),
            (|w| w.wrong = true, Refusal::Display),
            (|w| w.bands = 3, Refusal::Display),
        ];
        for (i, (change, reason)) in cases.into_iter().enumerate() {
            reset();
            world(change);
            match show(LIST) {
                // The panel did not take every row.
                Ok(None) => assert!(i >= 4),
                other => assert_eq!(other.err(), Some(reason)),
            }
            assert!(world(|w| w.source.is_null()));
            assert_eq!(events().contains(&"abandon".into()), i == 4);
        }
        reset();
        assert_eq!(show(&[TEXT]).err(), Some(Refusal::Request));
        let mut receipt = shown;
        let mut lent = visit(&[]);
        assert_eq!(replay(&[CLEAR], PLAIN, &mut receipt, 9, Some(&mut lent)), Err(Refusal::Changed));
        world(|w| w.list = 0x12);
        assert_eq!(replay(LIST, PLAIN, &mut receipt, 9, Some(&mut lent)), Err(Refusal::Changed));
        assert!(lent.rows.is_empty() && events().is_empty());
        reset();

        // A label in RAM and a private picture are not published.
        for (message, source) in [(c"R", 9), (c"A", 0)] {
            let popups = [Popup { message: message.as_ptr().cast(), ..NONE }];
            let mut receipt = shown;
            assert_eq!(replay(LIST, PLAIN, &mut receipt, source, Some(&mut visit(&popups))), Ok(None));
            assert!(!events().iter().any(|e| e.starts_with("publish")));
            assert_eq!(receipt.count(), usize::from(source == 0));
        }
        reset();

        // What the popup keeps below it.
        for (underlay, label, choice) in [
            (Underlay::Standard, "over0 0", "over0 0"),
            (Underlay::StatusDigits, "over0 0123456789%: APM", "over0 0123456789%: APM"),
            (Underlay::Bookmarks, "over1 0", "over1 0"),
            (Underlay::Settings, "over0 0", "over1 0"),
        ] {
            for (popup, expected) in [(LABEL, label), (Popup { options: (&raw const WIDGET).cast(), ..NONE }, choice)] {
                let popups = [popup];
                let mut receipt = shown;
                let style = Style { underlay, ..PLAIN };
                replay(LIST, style, &mut receipt, 9, Some(&mut visit(&popups))).unwrap();
                assert_eq!(events()[0], expected);
            }
        }
        reset();
        in_steps(&shown);
    }
    println!("Matched the blocks, loans and refusals of the device frame");
}
