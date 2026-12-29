//! The cases of frame.rs, inside the list module.
use crate::app::epub::children::list::HeaderSample;
use super::layered::{self as frame, Installed, Published, Style, Underlay, Window};
use super::layers::{Receipt, Refusal};
use super::leaves::{self, Custom, Header, Leaf};
use super::sleep_copy::{self, Commands, First};
use super::{Operations, Raw, Rows};
use crate::app::{popup::Facts, App, Leaves, Resources};
use crate::ui_plan::Recorder;
use crate::app::abi::Text;
use crate::xp_ui::scene::{Command, Kind, Rect, Refresh, Scene};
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
unsafe extern "C" fn turn(orientation: u8) {
    world(|w| w.orientation = orientation);
}
static LEAVES: Leaves = Leaves { render_orientation: turn };
static RESOURCES: Resources = Resources { font_owner: crate::app::FontOwner, popup_facts: facts, refresh: refresh_list };
pub static APP: App = App { epub: &LEAVES, resources: &RESOURCES };
const fn command(kind: Kind, resource: u32) -> Command {
    let mut c: Command = unsafe { std::mem::zeroed() };
    c.kind = kind as u8;
    c.resource = resource;
    c.rect = Rect { x: 8, y: 8, w: 32, h: 32 };
    c
}
const CLEAR: Command = command(Kind::Clear, 0);
const TEXT: Command = command(Kind::Text, 0);
fn scene(commands: &[Command]) -> Scene<'_> {
    Scene { commands, text: &[], interactions: &[], generation: 1, refresh: Refresh::None }
}
const LIST: &[Command] = &[CLEAR, TEXT];
const PLAIN: Style = Style::PLAIN;
struct Shared(Recorder);
unsafe impl Sync for Shared {}
static SHARED: Shared =
    Shared(Recorder { context: ptr::null_mut(), valid: None, resource: None, preview: ptr::null_mut() });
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
    let scene = scene(commands);
    counted(|| frame::show(&APP, &scene, &SHARED.0, PLAIN, ptr::null_mut(), Refresh::Fast))
}
unsafe fn replay(
    commands: &[Command],
    style: Style,
    receipt: &mut Receipt,
    source: usize,
    visit: Option<&mut Visit<'_>>,
) -> Result<Option<Refusal>, Refusal> {
    let scene = scene(commands);
    let published = Published { receipt, source: source as *const c_void, signature: 0, popups: true };
    counted(|| {
        let (visit, context) = match visit {
            Some(v) => (Some(visitor as _), ptr::from_mut(v).cast()),
            None => (None, ptr::null_mut()),
        };
        frame::replay(&APP, &scene, &SHARED.0, style, published, visit, context, 0x55 as Raw)
    })
}
unsafe fn prepare(window: Window) -> Result<Installed, Refusal> {
    let scene = scene(LIST);
    counted(|| frame::prepare(&APP, &scene, &SHARED.0, PLAIN, window, ptr::null_mut()))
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

    // A sample that the plan reads can change until the first band is transferred.
    let mut installed = prepare(Window::None).unwrap();
    crate::SAMPLE.set(1);
    assert!(counted(|| installed.renew()));
    refresh("sampled");
    let after = counted(|| installed.finish());
    assert!(after.complete && after.receipt.digest != shown.digest);
    let mut receipt = after.receipt;
    replay(LIST, PLAIN, &mut receipt, 9, Some(&mut visit(&[]))).unwrap();
    crate::SAMPLE.set(0);
    assert!(replay(LIST, PLAIN, &mut receipt, 9, Some(&mut visit(&[]))).is_err());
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
    let scene = scene(LIST);
    refuse_each(6, || {
        let again = counted(|| frame::reproduce(&APP, &scene, &SHARED.0, PLAIN, &receipt, 0))?;
        counted(|| again.give(&receipt, true, 0x55 as Raw))?;
        let (raw, operations) = world(|w| w.adopted);
        assert_eq!(((*operations).bytes.unwrap())(raw), 2 * 16 + 8 + 2 * size_of::<usize>());
        counted(|| ((*operations).release)(raw));
        Ok(())
    });
    world(|w| w.list = 0x12);
    assert_eq!(frame::reproduce(&APP, &scene, &SHARED.0, PLAIN, &receipt, 0).err(), Some(Refusal::Changed));
    reset();

    // Rows that take no popup.
    unsafe extern "C" fn plain(lent: Raw, rows: *mut Rows) {
        *lent.cast::<bool>() = (*rows).popup.is_none();
    }
    let mut lent = false;
    let published = Published { receipt: &mut receipt, source: ptr::null(), signature: 0, popups: false };
    let raw = ptr::from_mut(&mut lent).cast();
    counted(|| frame::replay(&APP, &scene, &SHARED.0, PLAIN, published, Some(plain), raw, ptr::null_mut())).unwrap();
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
        counted(|| frame::reproduce(&APP, &scene, &SHARED.0, PLAIN, receipt, signature)).map(|a| counted(|| drop(a)))
    };
    assert_eq!(take(&after.receipt, 0), Ok(()));
    assert_eq!(take(&wrong, after.signature), Ok(()));
    assert_eq!(take(&wrong, after.signature ^ 1), Err(Refusal::Changed));
    assert_eq!(take(&wrong, 0), Err(Refusal::Changed));
    reset();
}

type Copied = (Commands, Style);
unsafe extern "C" fn record_copy(copy: *const c_void, again: Raw) {
    let (copy, (commands, style)) = sleep_copy::value::<Copied>(copy);
    *again.cast::<Option<frame::Again>>() = commands.reproduce(copy, *style).ok();
}
unsafe extern "C" fn destroy_copy(copy: Raw) {
    sleep_copy::destroy::<Copied>(copy);
}
static COPY: sleep_copy::Screen = sleep_copy::Screen { record: record_copy, destroy: destroy_copy };
unsafe extern "C" fn draw_own(own: *const c_void, _: Raw, _: &Command, _: Rect) -> bool {
    let own = &*own.cast::<Custom>();
    outside(|| crate::event(format_args!("own {} {:?}", own.text.text(), own.words)));
    true
}

/// DetachedRows as C++ lays it out, with rows that say when they are used.
#[repr(C)]
struct Detached {
    flags: [bool; 2],
    owner: Raw,
    operations: *const Operations,
}
unsafe extern "C" fn page_band(raw: Raw, _: i32, _: i32) -> *const u8 {
    raw.cast()
}
unsafe extern "C" fn page_release(_: Raw) {
    crate::event("page released");
}
unsafe extern "C" fn page_prepare(_: Raw) -> bool {
    crate::event("page prepared");
    true
}
unsafe extern "C" fn page_drop(_: Raw) {
    crate::event("page dropped");
}
unsafe extern "C" fn page_bytes(_: Raw) -> usize {
    1000
}
static PAGE: [u8; 99 * 80] = [0x5a; 99 * 80];
static FIXED: Operations = Operations {
    band: page_band,
    release: page_release,
    prepare: None,
    release_pixels: None,
    scratch: None,
    bytes: Some(page_bytes),
    all_prepared: true,
};
static OPEN: Operations =
    Operations { prepare: Some(page_prepare), release_pixels: Some(page_drop), all_prepared: false, ..FIXED };

const RICH: &[Command] = &[
    CLEAR,
    command(Kind::TextHandle, 900),
    command(Kind::Fill, 0),
    command(Kind::Bitmap, 901),
    command(Kind::HintText, 902),
    command(Kind::Bitmap, 903),
    command(Kind::Bitmap, 904),
    command(Kind::Bitmap, 905),
    command(Kind::Bitmap, 906),
    command(Kind::Bitmap, 907),
];
const RICH_LEAVES: [&str; 9] = [
    "text1 Row",
    "header 77%",
    "text0 RAM",
    "text0 Red",
    "text3 Hint",
    "footer Rear,,Up,Down mapped1",
    "image32 mode2 flags1 [0, 0, 528, 792] turn2 flash",
    "own R\0b [3, 4]",
    "caption Red - help1",
];

/// Copy RICH from texts that are gone after this call. `R` marks a text in RAM.
unsafe fn copy_rich(receipt: &Receipt, first: First, below: Raw, style: Style) -> bool {
    let row = outside(|| *b"Row");
    let texts = outside(|| (c"Red".to_owned(), c"RAM".to_owned(), "Rear".to_owned(), b"R\0b".to_vec()));
    let mut cut = CLEAR;
    let ok = counted(|| {
        sleep_copy::capture(&APP, &COPY, receipt, below, first, 0x55 as Raw, || {
            let mut commands = Commands::copy(RICH, None)?;
            while let Some(command) = commands.next() {
                let leaf = match command.resource {
                    900 => Leaf::Text(Text::from_bytes(&row)),
                    901 => Leaf::Header(Header {
                        trailing: texts.1.as_ptr().cast(),
                        cut: &mut cut,
                        theme_rect: true,
                        ..Header::titled(texts.0.as_ptr().cast())
                    }),
                    902 => Leaf::label(c"Hint".as_ptr().cast())?,
                    903 => Leaf::Footer {
                        labels: ["Rear", "", "Up", "Down"].map(|l| {
                            Text::from_bytes(if l == "Rear" { texts.2.as_bytes() } else { l.as_bytes() })
                        }),
                        mapped: true,
                    },
                    904 => Leaf::Icon { bits: b"icon".as_ptr(), size: 32, scene_clip: true },
                    905 => Leaf::Custom(Custom { draw: draw_own, text: Text::from_bytes(&texts.3), words: [3, 4] }),
                    906 => Leaf::Nothing,
                    907 => {
                        Leaf::Caption { label: texts.0.as_ptr().cast(), trailing: ptr::null(), help: true }
                    }
                    _ => return None,
                };
                commands.push(leaf)?;
            }
            Some((commands, style))
        })
    });
    outside(|| drop(texts));
    ok
}

/// The leaves of one recording, without the scopes around them, and its status reads.
fn recorded(status: usize) -> Vec<String> {
    let all = events();
    assert_eq!(all.iter().filter(|e| *e == "status").count(), status);
    all.into_iter().filter(|e| !e.ends_with("scope") && e != "end" && e != "status").collect()
}

/// Record the shown Library header, then compare both recordings of its owned copy.
unsafe fn library_copy(shown: &Receipt) {
    use super::leaves::Source;
    use crate::app::library_list::session::HeaderHits;

    reset();
    let mut header = command(Kind::Bitmap, 900);
    header.style = 2; // Search
    header.rect = Rect { x: 0, y: 0, w: 528, h: 84 };
    let sample = HeaderSample { percentage: 82, charging: 1, ..HeaderSample::default() };
    let live = {
        let mut hits = HeaderHits {
            controls: Default::default(),
            count: 0,
            scratch: std::mem::MaybeUninit::uninit(),
        };
        let mut plan = crate::ui_plan::Plan(0x11);
        assert!(leaves::header(
            &mut plan, &header, Rect { x: 0, y: 0, w: 528, h: 792 }, &Header::titled(c"Red".as_ptr().cast()),
            &mut Some(sample), Source::Library(&mut hits, true),
        ));
        assert!(hits.count > 0);
        recorded(0)
    };
    assert!(live.iter().any(|s| s == "search image"));
    assert!(live.iter().any(|s| s.starts_with("image5 mode0 flags2 ")));

    // As in displayed::library_title, a status sample followed by a title.
    // 82 ('R') makes the fixture treat this text as RAM.
    let copy = || {
        let mut title = vec![0; size_of::<HeaderSample>()];
        title[..2].copy_from_slice(&sample.percentage.to_ne_bytes());
        title[2] = sample.charging;
        title.extend_from_slice(b"Red");
        counted(|| sleep_copy::described(
            &APP, &[CLEAR, header], shown, Some(sample), Underlay::Standard, First::Now, 0x55 as Raw,
            &mut |_| Some(Leaf::Custom(Custom {
                draw: xp_library_header_leaf, text: Text::from_bytes(&title), words: [0; 2],
            })),
        ))
    };

    // Refuse each allocation through the first freeze. No failed attempt
    // publishes a handle or leaves a live block.
    for request in 1.. {
        reset();
        DENY.set(request);
        if copy() {
            DENY.set(0);
            println!("Refused each of {} Library copy blocks", request - 1);
            assert!(request > 5);
            break;
        }
        assert!(world(|w| w.adopted.0.is_null()));
    }
    assert_eq!(recorded(0), live);
    let (raw, ops) = world(|w| w.adopted);
    let ops = &*ops;
    for pass in 0..2 {
        if pass == 1 {
            // The title and the header hits are gone. Prepare for the artwork.
            let empty = LIVE.get();
            for request in 1.. {
                DENY.set(request);
                if counted(|| ops.prepare.unwrap()(raw)) {
                    DENY.set(0);
                    break;
                }
                assert_eq!(LIVE.get(), empty);
                assert!((ops.band)(raw, 0, 80).is_null());
                events();
            }
            assert_eq!(recorded(0), live);
        }
        assert!(!(ops.band)(raw, 0, 80).is_null());
        counted(|| ops.release_pixels.unwrap()(raw));
        assert_eq!(ops.bytes.unwrap()(raw), 0);
        assert!((ops.band)(raw, 0, 80).is_null());
    }
    counted(|| (ops.release)(raw));
    reset();
    world(|w| w.move_during_record = true);
    assert!(!copy());
    assert!(world(|w| w.adopted.0.is_null()));
    reset();
    world(|w| w.list ^= 1);
    assert!(!copy());
    assert!(world(|w| w.adopted.0.is_null()));
    reset();
}

unsafe fn copies(shown: &Receipt) {
    library_copy(shown);
    let mut receipt = *shown;
    receipt.commands = RICH.len() as u16;
    let popups = [LABEL];
    replay(RICH, PLAIN, &mut receipt, 9, Some(&mut visit(&popups))).unwrap();
    events();

    // The first recording waits. It uses the orientation of the shown picture.
    world(|w| w.orientation = 2);
    assert!(copy_rich(&receipt, First::Later, ptr::null_mut(), PLAIN));
    assert!(events().is_empty());
    world(|w| w.orientation = 1);
    let (raw, operations) = world(|w| w.adopted);
    let operations = &*operations;
    assert!((operations.band)(raw, 0, 80).is_null() && (operations.bytes.unwrap())(raw) == 0);
    assert!((operations.scratch.unwrap())(raw).is_null() && !operations.all_prepared);
    let (prepare, drop_pixels) = (operations.prepare.unwrap(), operations.release_pixels.unwrap());
    let empty = LIVE.get();
    // Only the first recording reads the battery and the clock.
    for status in [1, 0] {
        assert!(counted(|| prepare(raw)));
        let mut expected = RICH_LEAVES.map(String::from).to_vec();
        expected.push("over0 0".into());
        assert_eq!(recorded(status), expected);
        assert_eq!(world(|w| w.orientation), 1);
        // A second request keeps the pixels.
        assert!(counted(|| prepare(raw)) && events().is_empty());
        assert!(!(operations.band)(raw, 0, 80).is_null() && !(operations.scratch.unwrap())(raw).is_null());
        assert_eq!((operations.bytes.unwrap())(raw), 2 * 16 + 8 + 2 * size_of::<usize>());
        counted(|| drop_pixels(raw));
        assert_eq!(LIVE.get(), empty);
    }
    // The picture must still be the same one.
    world(|w| w.list = 0x12);
    assert!(!counted(|| prepare(raw)));
    assert_eq!(LIVE.get(), empty);
    counted(|| (operations.release)(raw));
    reset();

    // With kerning active, only a reader list keeps the verified picture
    // between the sleep message and the artwork. Files and Library use Now.
    for first in [First::Now, First::Reader, First::ReaderPreview] {
        assert!(copy_rich(&receipt, first, ptr::null_mut(), PLAIN));
        let (raw, ops) = world(|w| w.adopted);
        let release = (*ops).release_pixels.unwrap();
        let bytes = (*ops).bytes.unwrap();
        let frozen = bytes(raw);
        assert_ne!(frozen, 0);
        counted(|| release(raw));
        assert_eq!(bytes(raw), if first == First::Now { 0 } else { frozen });
        counted(|| release(raw));
        assert_eq!(bytes(raw), 0);
        counted(|| ((*ops).release)(raw));
        reset();
    }

    // Each block in turn: the copy, its commands and leaves, three texts, and the picture.
    let mut blocks = 0;
    loop {
        reset();
        DENY.set(blocks + 1);
        world(|w| w.adopted.0 = ptr::null_mut());
        let copied = copy_rich(&receipt, First::ReaderPreview, ptr::null_mut(), PLAIN);
        let raw = world(|w| w.adopted.0);
        assert_eq!(copied, !raw.is_null());
        if copied {
            DENY.set(0);
            counted(|| (operations.release)(raw));
            break;
        }
        assert_eq!(LIVE.get(), 0, "a refused copy keeps a block");
        blocks += 1;
    }
    println!("Refused each of the {blocks} blocks of a sleep copy");
    assert!(blocks >= 12);
    reset();

    // Text of an arena and an unknown leaf are no copy.
    assert!(counted(|| Commands::copy(&[CLEAR, TEXT], None)).is_none());
    let other = [CLEAR, command(Kind::Bitmap, 1)];
    let mut commands = counted(|| Commands::copy(&other, None)).unwrap();
    assert!(counted(|| commands.push(Leaf::Nothing)).is_some() && commands.next().is_none());
    assert!(counted(|| commands.push(Leaf::Nothing)).is_none());
    counted(|| drop(commands));
    reset();

    // Rows of another screen stay below. They cost budget and pixels are compared.
    let page = |operations| Detached { flags: [true; 2], owner: PAGE.as_ptr().cast_mut().cast(), operations };
    let list = &RICH[1..];
    // A list with this byte is drawn over the page.
    world(|w| w.list = 0x91);
    let mixed = 0x5au8.wrapping_mul(3) ^ 0x91;
    let mut rows = page(&FIXED);
    let below = frame::Below::new(ptr::from_mut(&mut rows).cast());
    let style = Style { below, ..PLAIN };
    let over = scene(list);
    let installed = counted(|| frame::prepare(&APP, &over, &SHARED.0, style, Window::None, ptr::null_mut())).unwrap();
    assert_eq!(world(|w| w.budget), 24 * 1024 - 1000);
    refresh("chosen");
    let after = counted(|| installed.finish());
    assert!(after.complete && after.receipt.digest != shown.digest);
    assert!(counted(|| frame::prepare(&APP, &over, &SHARED.0, PLAIN, Window::None, ptr::null_mut())).is_err());
    for (operations, prepared) in [(&FIXED, true), (&OPEN, false)] {
        // The frame reads the rows at their address.
        (&raw mut rows.operations).write_volatile(operations);
        let again = counted(|| frame::reproduce(&APP, &over, &SHARED.0, style, &after.receipt, 0)).unwrap();
        counted(|| again.give(&after.receipt, false, 0x55 as Raw)).unwrap();
        let (raw, operations) = world(|w| w.adopted);
        assert_eq!((*operations).all_prepared, prepared);
        let band = (operations.as_ref().unwrap().band)(raw, 0, 80);
        assert!(std::slice::from_raw_parts(band, 99 * 80).iter().all(|b| *b == mixed));
        counted(|| ((*operations).release)(raw));
    }
    // The copy takes the rows. It drops their pixels too, if they can come back.
    let mut receipt = after.receipt;
    receipt.commands = RICH.len() as u16;
    for (operations, trace) in [(&FIXED, vec!["page released"]), (&OPEN, vec!["page prepared", "page dropped", "page released"])] {
        events();
        let mut rows = page(operations);
        assert!(copy_rich(&receipt, First::Now, ptr::from_mut(&mut rows).cast(), PLAIN));
        assert!(rows.operations.is_null() && rows.flags == [true; 2]);
        let (raw, copy) = world(|w| w.adopted);
        assert_eq!((*copy).prepare.is_some(), trace.len() == 3);
        assert_eq!(*((*copy).band)(raw, 0, 80), mixed);
        assert_eq!(((*copy).bytes.unwrap())(raw), 1000 + 16);
        if let Some(drop_pixels) = (*copy).release_pixels {
            counted(|| drop_pixels(raw));
        }
        counted(|| ((*copy).release)(raw));
        let seen: Vec<_> = events().into_iter().filter(|e| e.starts_with("page")).collect();
        assert_eq!(seen, trace);
    }
    assert!(frame::Below::new(ptr::null_mut()).is_none());
    assert!(frame::Below::new(ptr::from_mut(&mut page(ptr::null())).cast()).is_none());
    reset();
}

pub fn run() {
    unsafe {
        reset();
        let shown = show(LIST).unwrap().unwrap();
        assert_eq!(events(), ["install", "window2 own0", "refresh list1 window1", "detach"]);
        assert_eq!(shown.commands, 2);
        // The list uses the history of its screen.
        let mut history = crate::app::column_damage::History;
        let scene = scene(LIST);
        frame::show(&APP, &scene, &SHARED.0, PLAIN, &mut history, Refresh::Fast).unwrap();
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
        copies(&shown);
    }
    println!("Matched the blocks, loans and refusals of the device frame");
}
