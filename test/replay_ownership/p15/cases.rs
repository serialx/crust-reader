//! Show, visit, copy and rebuild each list of the displayed record.
use crate::{
    app::{
        epub::{
            children::displayed::{self, Labels, Live, Rebuild, Rows, FILES, LIBRARY},
            EpubSession,
        },
        files::device::Display,
        library_list::session::{HeaderHits, Window},
        presentation_source::Source,
        row_presenter::chapter_cuts::Cuts,
        scene::list::{layered, sleep_copy},
    },
    events, world, Raw, Table, DENY, LIVE,
};
use std::{ffi::CString, mem::MaybeUninit, ptr, sync::atomic::Ordering};
use xp_ui::{
    home::{file_view, library_view},
    reader_chrome::list::{self, Screen},
    scene::{Command, Kind, Rect},
    utility,
};

const OVERLAY: u32 = 0x4000_0000;
const TRASH: u32 = 0x8000_0008;
const SAMPLE: u32 = 81;

fn command(kind: Kind, resource: u32) -> Command {
    Command {
        kind: kind as u8,
        resource,
        generation: 1,
        font: 5,
        max_lines: 1,
        rect: Rect {
            x: 4,
            y: 0,
            w: 200,
            h: 24,
        },
        ..Command::default()
    }
}
fn list(rows: &[(Kind, u32)]) -> Vec<Command> {
    let mut list = vec![Command {
        kind: Kind::Clear as u8,
        ..Command::default()
    }];
    list.extend(rows.iter().map(|&(kind, id)| command(kind, id)));
    list
}
fn table(rows: &[(u32, &str)]) -> Table {
    Table(
        rows.iter()
            .map(|&(id, text)| (id, CString::new(text).unwrap()))
            .collect(),
    )
}

/// The percent dialog above a menu that each request builds again.
pub struct Overlay(Table);
impl Overlay {
    pub fn commands(&self) -> Vec<Command> {
        use Kind::*;
        list(&[
            (TextHandle, list::HEADER),
            (TextHandle, 1),
            (HintText, list::FOOTER),
            (TextHandle, OVERLAY | 1),
            (Bitmap, OVERLAY | utility::KEY_DELETE),
            (HintText, OVERLAY | utility::KEY_FOOTER),
            (HintText, OVERLAY | utility::FOOTER),
        ])
    }
    pub fn labels(&self) -> Labels {
        Labels {
            overlay: true,
            ..labels(Screen::Menu as u8, &self.0)
        }
    }
}
unsafe extern "C" fn text(owner: Raw, handle: u32) -> *const u8 {
    (*owner.cast::<Table>()).at(handle)
}
fn labels(kind: u8, table: &Table) -> Labels {
    Labels {
        kind,
        flag: false,
        overlay: false,
        text,
        owner: ptr::from_ref(table).cast_mut().cast(),
        header: ptr::null_mut(),
    }
}

/// The storage of the record in its owner, and the shown list.
struct Shown {
    slot: Box<MaybeUninit<[u64; 24]>>,
    name: &'static str,
}
/// Show a list of Files or Library.
unsafe fn shelf(shown: &mut Shown, commands: &[Command], labels: &Labels) -> Option<Live> {
    let mut live = None;
    displayed::prepare_shelf(shown.raw(), commands, labels, &mut live);
    live
}
impl Shown {
    fn new(name: &'static str) -> Self {
        Self {
            slot: Box::new(MaybeUninit::uninit()),
            name,
        }
    }
    fn raw(&mut self) -> Raw {
        self.slot.as_mut_ptr().cast()
    }
    /// Publish the hits and refresh before the loan ends. The next source is the list.
    unsafe fn end(&mut self, live: Live, picture: &str, window: &str) {
        crate::note("refresh");
        drop(live);
        let mut log = events();
        log.retain(|e| !e.starts_with("space") && !e.starts_with("header") && e != "Bookmarks");
        let shown = format!("{} bands=2", self.name);
        let mut order = vec!["status", window, picture, "refresh", "finish", "show", &shown];
        if !log.iter().any(|e| e == "status") {
            order.remove(0);
        }
        assert_eq!(log, order);
        assert_eq!(world(|w| w.current.get()), self.raw().cast_const());
    }
    unsafe fn ask(&mut self, visit: bool, repeat: bool) -> Option<String> {
        unsafe extern "C" fn count(raw: Raw, _: Raw) {
            *raw.cast::<u32>() += 1;
        }
        let slot = self.raw();
        let source = &*slot.cast::<Source>();
        assert_eq!(source.owner, slot);
        let (mut visits, mut out) = (0u32, String::new());
        events();
        let done = if visit {
            let context = ptr::from_mut(&mut visits).cast();
            (source.replay)(slot, Some(count), context, ptr::null_mut(), repeat)
        } else {
            let rows = ptr::from_mut(&mut out).cast();
            (source.replay)(slot, None, ptr::null_mut(), rows, repeat)
        };
        assert_eq!(visits, u32::from(visit && done));
        if visit && done {
            let log = events();
            out = log.into_iter().rfind(|e| e.contains('|')).unwrap();
        }
        done.then_some(out)
    }
    /// Every way to ask for the rows of the shown list.
    unsafe fn requests(&mut self, picture: &str) {
        let slot = self.raw();
        let replay = (*slot.cast::<Source>()).replay;
        unsafe extern "C" fn never(_: Raw, _: Raw) {
            unreachable!()
        }
        let rows: Raw = ptr::from_mut(&mut String::new()).cast();
        assert!(!replay(ptr::null_mut(), Some(never), rows, ptr::null_mut(), false));
        assert!(!replay(slot, Some(never), rows, rows, true));
        assert!(!replay(slot, None, rows, ptr::null_mut(), false));

        for repeat in [false, true] {
            assert_eq!(self.ask(true, repeat).as_deref(), Some(picture));
        }
        assert_eq!(self.ask(false, false).as_deref(), Some(picture));
        // A refused copy is one set of frozen rows.
        for reason in ["commands", "leaf", "capture"] {
            fail(reason);
            assert_eq!(self.ask(false, true).as_deref(), Some(picture), "{reason}");
        }
        for reason in ["frame", "plan"] {
            fail(reason);
            assert!(self.ask(true, false).is_none() && self.ask(false, false).is_none());
            assert_eq!(self.ask(false, true).is_some(), reason == "frame");
            drop(copied());
        }
        fail("");
        assert_eq!(self.ask(false, true).as_deref(), Some("copy"));
    }
}
fn fail(name: &'static str) {
    world(|w| w.fail.set(name));
}
fn copied() -> Option<Box<sleep_copy::Stored>> {
    let copy = world(|w| w.copy.replace(ptr::null_mut()));
    (!copy.is_null()).then(|| unsafe { Box::from_raw(copy) })
}
unsafe fn rebuilt(
    shown: &mut Shown,
    commands: &[Command],
    labels: &Labels,
) -> Option<String> {
    let (receipt, status) = displayed::picture(shown.raw());
    // The activity and its record are gone.
    shown.slot.write([0xa5a5; 24]);
    let mut rebuild = Rebuild {
        receipt: &receipt,
        status,
        again: None,
    };
    let done = rebuild.record(commands, labels);
    assert_eq!(done, rebuild.again.is_some());
    rebuild.again.map(|layered::Again(picture)| picture)
}

#[cfg(not(feature = "simple-band-compare"))]
unsafe fn reader(kind: Screen, empty: bool) {
    use Kind::*;
    let commands = list(&[
        (TextHandle, list::HEADER),
        (TextHandle, 1),
        (Bitmap, 9),
        (Bitmap, TRASH),
        (HintText, list::HELP),
        (HintText, list::FOOTER),
    ]);
    let mut names = Box::new(table(&[
        (list::HEADER, "Title"),
        (1, "First"),
        (list::HELP, "Hold"),
    ]));
    let end = kind == Screen::End;
    let bookmarks = kind == Screen::Bookmarks;
    let theme = matches!(kind, Screen::Menu | Screen::Chapters);
    let confirm = match empty {
        true => "",
        false if end => "Open",
        false => "Select",
    };
    let rest = format!("icon32b|icon24t|help Hold|(Back,{confirm},Up,Down false)");
    let picture = format!("[Title {SAMPLE} {theme}]|First@0|{rest}");
    let mut shown = Shown::new(if end { "End of book" } else { "Reader list" });
    let leaves = |names: &Table| Labels {
        flag: empty,
        ..labels(kind as u8, names)
    };
    let show = |shown: &mut Shown, names: &Table| {
        let slot = shown.raw();
        displayed::prepare(slot, &commands, &leaves(names), None, ptr::null_mut())
    };
    let complete = |live: &Live, names: &Table| {
        let rows = Rows::List(commands.as_ptr(), ptr::from_ref(names));
        live.retain(kind as u8, empty, commands.len() as u16, rows);
    };
    let live = show(&mut shown, &names).unwrap();
    assert_eq!(u32::from(live.status().percentage), SAMPLE);
    complete(&live, &names);
    let spaces = world(|_| events());
    assert_eq!(spaces.iter().any(|e| e == "space 1"), kind == Screen::Menu);
    assert_eq!(spaces.iter().any(|e| e == "Bookmarks"), bookmarks);
    spaces.into_iter().for_each(crate::note);
    let window = if end { "None" } else { "ReaderMenu" };
    shown.end(live, &picture, window);
    shown.requests(&picture);

    let copy = copied().unwrap();
    // The live labels change. A visit is refused, and the copy keeps its texts.
    names.0.insert(1, c"Second".into());
    assert!(shown.ask(true, false).is_none() && shown.ask(false, true).is_none());
    names.0.remove(&1);
    assert!(shown.ask(true, false).is_none() && shown.ask(false, true).is_none());
    names.0.insert(1, c"First".into());
    assert_eq!(sleep_copy::picture(&copy).as_deref(), Some(&*picture));

    // A picture that the panel did not take is not a source.
    let old = Shown::new("old");
    world(|w| w.current.set(ptr::from_ref(&old).cast()));
    fail("panel");
    let live = show(&mut shown, &names).unwrap();
    complete(&live, &names);
    drop(live);
    assert!(world(|w| w.current.get()) == ptr::from_ref(&old).cast());
    for reason in ["install", "plan"] {
        fail(reason);
        assert!(show(&mut shown, &names).is_none());
    }
    fail("");
    let live = show(&mut shown, &names).unwrap();
    complete(&live, &names);
    drop(live);

    // A kept list has the header of the picture. The panel does not show the slot any more.
    events();
    let again = rebuilt(&mut shown, &commands, &leaves(&names));
    assert_eq!(again.as_deref(), Some(&*picture));
    assert!(!events().iter().any(|e| e == "status"));
}

#[cfg(not(feature = "simple-band-compare"))]
unsafe fn percent() {
    use crate::app::epub::children::owned::Percent;
    let owner = Percent(Overlay(table(&[
        (list::HEADER, "Title"),
        (1, "First"),
        (OVERLAY | 1, "50%"),
    ])));
    let parent = EpubSession;
    let steps = "(Back,Select,Up,Down false)";
    let keypad = "keypad Back,Select,<,>,^,v";
    let picture = format!(
        "[Title 42 true]|First@0|{steps}|50%@0|icon28d|{keypad}|(Back,Select,-,+ false)"
    );
    let mut shown = Shown::new("Menu percent");
    let status = crate::app::epub::children::list::HeaderSample {
        percentage: 42,
        ..Default::default()
    };
    for (files, styles) in [(true, &["space 1", "space 3"][..]), (false, &["space 1"][..])] {
        world(|w| w.file_metrics.set(files));
        let commands = owner.0.commands();
        let labels = owner.0.labels();
        events();
        let live = displayed::prepare(
            shown.raw(),
            &commands,
            &labels,
            Some(status),
            ptr::null_mut(),
        )
        .unwrap();
        live.retain(Screen::Menu as u8, false, 2, Rows::Percent(&owner, &parent));
        let log = events();
        assert!(log.starts_with(&styles.iter().map(|s| s.to_string()).collect::<Vec<_>>()));
        assert_eq!(log.iter().filter(|e| e.starts_with("space")).count(), styles.len());
        log.into_iter().for_each(crate::note);
        shown.end(live, &picture, "ReaderMenu");
    }
    world(|w| w.file_metrics.set(true));
    shown.requests(&picture);
    let copy = copied().unwrap();
    assert_eq!(sleep_copy::picture(&copy).as_deref(), Some(&*picture));
    // A count that the dialog does not have is refused before any row is lent.
    let live = displayed::prepare(
        shown.raw(),
        &owner.0.commands(),
        &owner.0.labels(),
        Some(status),
        ptr::null_mut(),
    )
    .unwrap();
    live.retain(Screen::Menu as u8, false, 3, Rows::Percent(&owner, &parent));
    drop(live);
    assert!(shown.ask(true, false).is_none() && shown.ask(false, true).is_none());
}

#[cfg(not(feature = "simple-band-compare"))]
/// The contents list draws its titles from the saved lengths while the font files are open.
unsafe fn chapters() {
    let mut commands = list(&[(Kind::TextHandle, 1), (Kind::TextHandle, 5)]);
    for c in &mut commands[1..] {
        c.rect.w = 100;
    }
    let names = table(&[(1, "The first chapter"), (5, "Second")]);
    let picture = "The firs…@0|Second@0";
    let mut shown = Shown::new("Reader list");
    let mut cuts = Cuts {
        first: 1,
        stride: 4,
        ..Cuts::default()
    };
    let mut draw = |cuts: &mut Cuts| {
        world(|w| w.measured.set(0));
        events();
        let labels = labels(Screen::Chapters as u8, &names);
        let live = displayed::prepare(shown.raw(), &commands, &labels, None, cuts)?;
        let rows = Rows::List(commands.as_ptr(), &names);
        live.retain(Screen::Chapters as u8, false, 3, rows);
        shown.end(live, picture, "ReaderMenu");
        let first = world(|w| w.measured.get());
        // A replay does not read the lengths.
        assert_eq!(shown.ask(true, false).as_deref(), Some(picture));
        assert_eq!(world(|w| w.measured.get()), first);
        Some(first)
    };
    let full = draw(&mut cuts).unwrap();
    assert_eq!(cuts.lengths[..2], ["The firs".len() as u16, 0]);
    // The lengths have the generation after the glyphs were read in.
    assert_eq!(cuts.generation, world(|w| w.fonts.get()));
    let moved = draw(&mut cuts).unwrap();
    assert!(moved < full, "{moved} {full}");
    world(|w| w.fonts.set(w.fonts.get() + 0x1_0000));
    assert_eq!(draw(&mut cuts), Some(full));
    // The painter cuts the titles while the metrics come from flash.
    world(|w| w.file_metrics.set(false));
    assert_eq!(draw(&mut cuts), Some(0));
    world(|w| w.file_metrics.set(true));
    // A picture without all its glyphs is shown, but its lengths are not used again.
    fail("partial");
    draw(&mut cuts).unwrap();
    assert_eq!(cuts.generation, 0);
    fail("");
    assert_eq!(draw(&mut cuts), Some(full));
    // No memory for the line refuses the picture.
    fail("title");
    assert!(draw(&mut cuts).is_none());
    fail("");
    DENY.store(false, Ordering::Relaxed);
}

fn buttons(table: &mut Table) {
    for (i, text) in ["Back", "Open", "", "Down"].iter().enumerate() {
        if !text.is_empty() {
            let text = CString::new(*text).unwrap();
            table.0.insert(0x8000_0120 + i as u32, text);
        }
    }
}
/// Save one cut in the commands, as the row presenter does for a name of two lines.
fn cut(commands: &mut [Command], row: usize, first: u16, second: u16) {
    let fonts = world(|w| w.fonts.get());
    (commands[0].text_start, commands[0].text_len) = (fonts as u16, (fonts >> 16) as u16);
    let c = &mut commands[row];
    (c.max_lines, c.width) = (2, 24);
    (c.text_start, c.text_len) = (first, second);
}

unsafe fn files() {
    use file_view::{FOOTER, HEADER_FOLDER, HEADER_PICKER, HEADER_ROOT};
    use Kind::*;
    let mut names = table(&[
        (HEADER_FOLDER, "Folder"),
        (HEADER_ROOT, "Root"),
        (HEADER_PICKER, "Picker"),
        (5, "One long name"),
        (6, "x.epub"),
    ]);
    buttons(&mut names);
    let display = Display(names);
    let mut shown = Shown::new("Reader list");
    let rows = "icon24x|icon24t|(Back,Open,,Down true)";
    for (header, title, long) in [
        (HEADER_FOLDER, "Folder", false),
        (HEADER_FOLDER, "Folder", true),
        (HEADER_ROOT, "Root", true),
        (HEADER_PICKER, "Picker", false),
    ] {
        let mut commands = list(&[
            (TextHandle, header),
            (TextHandle, 5),
            (Bitmap, 6),
            (Bitmap, TRASH),
            (HintText, FOOTER),
        ]);
        cut(&mut commands, 2, 8, 4);
        let top = if long && header == HEADER_FOLDER {
            String::new()
        } else {
            format!("[{title} {SAMPLE} false]|")
        };
        let picture = format!("{top}One long@0|name@12|{rows}");
        let whole = format!("{top}One long name@0|{rows}");
        let leaves = Labels {
            flag: long,
            ..labels(FILES, &display.0)
        };
        events();
        let live = shelf(&mut shown, &commands, &leaves).unwrap();
        let count = commands.len() as u16;
        live.retain(FILES, long, count, Rows::Files(commands.as_ptr(), &display));
        shown.end(live, &picture, "List");
        // The painter of this test does not wrap, so only the first picture has two lines.
        assert!(shown.ask(true, false).is_none());
        // Without a usable cut the ordinary layout draws the first picture too.
        commands[0].text_start ^= 1;
        let live = shelf(&mut shown, &commands, &leaves).unwrap();
        live.retain(FILES, long, count, Rows::Files(commands.as_ptr(), &display));
        shown.end(live, &whole, "List");
        shown.requests(&whole);
        assert_eq!(sleep_copy::picture(&copied().unwrap()).as_deref(), Some(&*whole));
        let again = rebuilt(&mut shown, &commands, &leaves);
        assert_eq!(again.as_deref(), Some(&*whole));
        // A name that cannot be read any more refuses the list.
        let empty = Table::default();
        assert!(shelf(&mut shown, &commands, &labels(FILES, &empty)).is_none());
    }
}

unsafe fn library() {
    use library_view::{FOOTER, HEADER, HELP};
    use Kind::*;
    let mut commands = list(&[
        (TextHandle, HEADER),
        (TextHandle, 5),
        (Bitmap, 6),
        (Bitmap, TRASH),
        (HintText, 0x8000_0203),
        (HintText, 0x8000_0204),
        (HintText, HELP + 1),
        (HintText, HELP + 4),
        (HintText, FOOTER),
    ]);
    commands[6].paint = 1;
    let mut names = table(&[
        (HEADER, "Books"),
        (5, "Name"),
        (6, "7"),
        (HELP + 1, "One"),
        (HELP + 4, "Four"),
    ]);
    buttons(&mut names);
    let window = Window(names);
    let mut hits = HeaderHits {
        published: 0,
        scratch: [0; 16],
    };
    let header = ptr::from_mut(&mut hits);
    let leaves = Labels {
        header,
        ..labels(LIBRARY, &window.0)
    };
    let marks = "mark[7, 0, 4, 6, 10, 6][4, 0, 204, 24]0|mark[4, 0, 10, 0, 7, 6][4, 0, 204, 24]1";
    let picture = format!(
        "library Books {SAMPLE}|Name@0|icon32s|icon24t|{marks}|help One|help Four|(Back,Open,,Down true)"
    );
    let mut shown = Shown::new("Reader list");
    let count = commands.len() as u16;
    let rows = || Rows::Library(commands.as_ptr(), &window, header);
    let live = shelf(&mut shown, &commands, &leaves).unwrap();
    live.retain(LIBRARY, false, count, rows());
    shown.end(live, &picture, "List");
    assert_eq!((*header).published, 1);
    shown.requests(&picture);
    let copy = copied().unwrap();
    // Replays and copies change no controls. A copy has no loan of the header scratch.
    assert_eq!((*header).published, 1);
    (*header).scratch.fill(0x33);
    events();
    assert_eq!(sleep_copy::picture(&copy).as_deref(), Some(&*picture));
    assert_eq!(events(), ["header own"]);
    assert_eq!((*header).scratch, [0x33; 16]);
    fail("header");
    assert!(shown.ask(true, false).is_none() && shown.ask(false, true).is_none());
    assert!(shelf(&mut shown, &commands, &leaves).is_none());
    fail("");
    let again = rebuilt(&mut shown, &commands, &leaves);
    assert_eq!(again.as_deref(), Some(&*picture));
    assert_eq!((*header).published, 2);
}

/// A popup layer keeps its base list. The base is not the shown source, so it has frozen rows.
unsafe fn covered() {
    let display = Display(table(&[(6, "Row")]));
    let commands = list(&[(Kind::TextHandle, 6), (Kind::TextHandle, 6)]);
    let mut shown = Shown::new("Reader list");
    let live = shelf(&mut shown, &commands, &labels(FILES, &display.0)).unwrap();
    live.retain(FILES, false, 3, Rows::Files(commands.as_ptr(), &display));
    drop(live);
    assert_eq!(shown.ask(false, true).as_deref(), Some("copy"));
    drop(copied());
    let layer = 0u64;
    world(|w| w.current.set(ptr::from_ref(&layer).cast()));
    assert_eq!(shown.ask(false, true).as_deref(), Some("Row@0|Row@0"));
    assert_eq!(shown.ask(true, false).as_deref(), Some("Row@0|Row@0"));
}

pub unsafe fn run() {
    world(|w| {
        w.fonts.set(0x1_0007);
        w.file_metrics.set(true);
    });
    crate::app::scene::list::target();
    let mut parts: Vec<(&str, Box<dyn Fn()>)> = vec![
        ("files", Box::new(|| files())),
        ("library", Box::new(|| library())),
        ("covered", Box::new(|| covered())),
    ];
    #[cfg(not(feature = "simple-band-compare"))]
    {
        use Screen::*;
        for kind in [Menu, Chapters, Bookmarks, Clippings, End] {
            parts.push(("reader", Box::new(move || reader(kind, false))));
        }
        parts.push(("empty", Box::new(|| reader(Bookmarks, true))));
        parts.push(("percent", Box::new(|| percent())));
        parts.push(("chapters", Box::new(|| chapters())));
    }
    for (name, part) in parts {
        drop(events());
        let before = LIVE.load(Ordering::Relaxed);
        part();
        drop(events());
        drop(copied());
        assert_eq!(LIVE.load(Ordering::Relaxed), before, "leaked blocks: {name}");
    }
    println!("Passed: pictures, replays, copies and rebuilds of the displayed lists");
}
