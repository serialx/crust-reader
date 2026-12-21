#[allow(dead_code)]
#[path = "../h4/loans.rs"]
mod loans;
#[allow(dead_code)]
#[path = "../h7/options.rs"]
mod options;
#[allow(dead_code)]
#[path = "../../../rust/crates/xp-ui/src/scene.rs"]
mod scene;
mod sleep;
use loans::{Detached, Loan};
use options::{Live, Rect, Saved};
use scene::{Command, Kind};
use sleep::*;
use std::ffi::{c_char, CStr, CString};

extern "C" {
    fn start(name: *const c_char, deny: i32) -> *mut Detached;
    fn capture(commands: *const Command, used: u16, capacity: u16) -> *mut Detached;
    fn newPixels() -> *mut Detached;
    fn repeatable() -> bool;
    fn finish();
}
// Native events borrow terminated fixture labels only for this call.
#[no_mangle]
unsafe extern "C" fn note(label: *const c_char, n: i32) {
    println!("{} {n}", CStr::from_ptr(label).to_str().unwrap());
}

struct Host {
    case: &'static str,
    deny: i32,
    attempts: i32,
    builds: i32,
    angle: i32,
}

impl Host {
    fn allocate(&mut self) -> Option<()> {
        self.attempts += 1;
        println!("allocate {}", self.attempts);
        (self.attempts != self.deny).then_some(())
    }
    fn copy(&mut self, n: usize) -> Option<()> {
        println!("length {n}");
        self.allocate()
    }
    fn orient(&mut self, n: i32) {
        println!("angle {n}");
        self.angle = n;
    }
    fn frame(&mut self) -> Option<()> {
        self.allocate()?;
        self.builds += 1;
        println!("frame {}", self.builds);
        Some(())
    }
    fn acquire(&self, id: u32) -> Option<u32> {
        println!("acquire {id}");
        (self.case != "acquire" || id != 7).then_some(id)
    }
    fn release(id: u32) {
        println!("release {id}");
    }
    fn underlay(&self) {
        println!("underlay 0");
    }
    fn message(&self, s: &str, n: i16) {
        println!("{s} {n}");
    }
    fn replay(&self, standalone: bool, battery: u8) {
        println!("replay {}\nbattery {battery}", standalone as u8);
    }
    fn command(&self, c: &Command) {
        println!("command {}", c.kind);
        if c.kind != Kind::Clear as u8 {
            println!("resource {}", c.resource);
        }
    }
    fn freeze(&self, c: &Command, l: &Leaf) -> Option<()> {
        use Shape::*;
        let binary = || {
            let [a, 0, b, 0] = l.data[..] else {
                panic!("binary copy")
            };
            println!("binary {}", u16::from_be_bytes([a, b]));
        };
        match l.shape {
            Text => println!("{} 0", l.label(0)?),
            Header(back) => println!("{} {}\n{} 0", l.label(0)?, back as u8, l.label(1)?),
            Footer => {
                for i in 0..4 {
                    println!("{} 0", l.label(i).unwrap_or("-"));
                }
            }
            Qr(modules) => {
                println!("qr {modules}");
                binary();
            }
            Icon { width, scene_clip } => {
                let left = if scene_clip { 2 } else { 2.max(c.rect.x) };
                println!("icon {width}\nclip {left}\nwhite {}", (c.paint == 1) as u8);
            }
            Bytes(_) | Prepared | PreparedBytes(_) | Custom => {
                println!("custom 2");
                assert_eq!(l.ready(c), matches!(l.shape, Prepared | PreparedBytes(_)));
                if let Bytes(offset) | PreparedBytes(offset) = l.shape {
                    binary();
                    println!("offset {offset}");
                } else {
                    println!("{} 0", l.label(0)?);
                }
                if self.case == "record" {
                    return None;
                }
            }
        }
        Some(())
    }
    fn dialog(&self, saved: &Saved, index: i16, reader: bool) -> Option<()> {
        let m = options::Metrics {
            safe: Rect(0, 0, 320, 480),
            margin: 8,
            pad: 12,
            gap: 5,
            line: 16,
            selection_pad: 6,
            radius: 10,
            border: 2,
            pill: 8,
        };
        options::Dialog::Saved(saved)
            .record(index as usize, !reader, &m, &mut Selection(index))
            .then_some(())?;
        (!reader || self.case != "dialog-fail").then_some(())
    }
    fn verify_and_deliver(&self) -> Option<Loan> {
        println!("verify 0");
        if self.case == "digest" || (self.case == "second-fail" && self.builds == 2) {
            return None;
        }
        println!("deliver 0");
        // Native fixture hands off a fresh handle with a static operation table.
        unsafe { Loan::take(newPixels()) }
    }
}

struct Selection(i16);
impl options::Target for Selection {
    fn hints(&mut self) {}
    fn lines(&mut self, _: Rect, _: &str, _: bool, _: u8, _: bool) -> i32 {
        unreachable!()
    }
    fn draw(&mut self, _: Rect, op: options::Op) {
        if let options::Op::Text(s, options::Ink::White, ..) = op {
            println!("{s} {}", self.0);
        }
    }
}

fn widget(labels: &[String]) -> Live<'_> {
    Live {
        header: [None; 3],
        labels,
        first: 0,
        current: 0,
        follow: false,
        scroll: 0,
    }
}
fn candidate(
    host: &mut Host,
    parent: *mut Detached,
    commands: Option<&[Command]>,
    used: usize,
) -> Option<Sleep> {
    let case = host.case;
    let labels = ["old".into(), "List".into(), "Reader".into()];
    let option = widget(&labels);
    let route = match case {
        "network" | "network-stale" => Route::Network,
        "suspended" => Route::Suspended,
        _ => Route::Current,
    };
    let (source, other) = (1u8, 1u8);
    let displayed = match case {
        "stale" | "network-stale" | "suspended" => &other,
        _ => &source,
    };
    let first = if case == "suspended" {
        Popup::Empty
    } else {
        Popup::Message("Wait", -7)
    };
    let second = if case == "popup" {
        Popup::Invalid
    } else {
        Popup::Options(&option, 1)
    };
    let reader = matches!(route, Route::Current).then_some((&option, 2));
    let input = Input {
        source: &source,
        displayed,
        route,
        commands,
        used,
        battery: 83,
        popups: [first, second],
        reader,
    };
    let title = CString::new("Header").unwrap();
    let next = CString::new("Next").unwrap();
    let bytes = [3, 0, 9];
    let describe = |c: &Command| {
        use Shape::*;
        println!("describe {}", c.resource);
        if case == "describe" && c.font == 4 {
            return None;
        }
        let mut labels = [None; 4];
        let rom = Some(Label::Rom("ROM"));
        let header = Some(Label::Local(&title));
        labels[0] = Some(Label::Local(&next));
        let shape = [
            Header(true),
            Text,
            Footer,
            Qr(21),
            Bytes(2),
            Prepared,
            PreparedBytes(2),
            Custom,
            Icon {
                width: 17,
                scene_clip: false,
            },
            Icon {
                width: 17,
                scene_clip: true,
            },
        ][c.font as usize];
        match shape {
            Header(_) => labels = [header, rom, None, None],
            Footer => labels = [labels[0], rom, None, header],
            Custom => labels[0] = rom,
            Icon { .. } => labels[0] = None,
            _ => (),
        }
        let binary = (case != "missing" || !matches!(shape, Qr(_))).then_some(bytes.as_slice());
        Some(Description {
            shape,
            labels,
            binary,
        })
    };
    // start lent this single-threaded fixture its exclusive predecessor.
    unsafe { Sleep::capture(input, parent, repeatable(), host, describe) }
}

enum Rows {
    Native(Option<Loan>),
    Rust(Option<Sleep>),
}
impl Rows {
    fn present(&self) -> bool {
        match self {
            Self::Native(slot) => slot.is_some(),
            Self::Rust(slot) => slot.is_some(),
        }
    }
    fn prepare(&mut self, host: &mut Host) -> bool {
        match self {
            Self::Native(slot) => Loan::prepare(slot),
            Self::Rust(slot) => Sleep::prepare(slot, host),
        }
    }
    fn pixels(&mut self) -> Option<&mut Loan> {
        match self {
            Self::Native(slot) => slot.as_mut(),
            Self::Rust(slot) => slot.as_mut()?.pixels(),
        }
    }
    fn discard(&mut self) -> bool {
        match self {
            Self::Native(slot) => slot.as_mut().unwrap().release_pixels(),
            Self::Rust(slot) => slot.as_mut().unwrap().discard(),
        }
    }
}
fn exercise(native: bool, case: &'static str, deny: i32) {
    println!("case {case} {deny}");
    let mut host = Host {
        case,
        deny,
        angle: 1,
        attempts: 0,
        builds: 0,
    };
    use Kind::*;
    let mut commands = [
        Clear, TextHandle, TextHandle, TextHandle, Bitmap, Page, Bitmap, Page, TextHandle, Bitmap,
        Bitmap, Text,
    ]
    .map(|kind| Command {
        kind: kind as u8,
        generation: 1,
        ..Command::default()
    });
    for (n, c) in commands[1..].iter_mut().enumerate() {
        c.font = n as i32;
        c.resource = 90 - (n % 3) as u32;
        c.rect = scene::Rect {
            x: 5,
            y: 0,
            w: 10,
            h: 10,
        };
        c.paint = (n % 2) as u8;
    }
    match case {
        "inline" => commands[1].kind = Text as u8,
        "hint" => commands[1].kind = HintText as u8,
        "generation" => commands[3].generation = 2,
        _ => (),
    }
    let used = match case {
        "empty" => 0,
        "capacity" => 13,
        _ => 11,
    };
    let src = (case != "null").then_some(commands.as_slice());
    let name = CString::new(case).unwrap();
    // Native globals and the lent command slice are exclusive until capture returns.
    let parent = unsafe { start(name.as_ptr(), deny) };
    let mut rows = if native {
        Rows::Native(unsafe {
            Loan::take(capture(
                src.map_or(std::ptr::null(), |s| s.as_ptr()),
                used,
                commands.len() as u16,
            ))
        })
    } else {
        Rows::Rust(candidate(&mut host, parent, src, used as usize))
    };
    commands.fill(Command::default());
    assert_eq!(host.angle, 1);
    host.angle = 3;
    println!("exit {}", rows.present() as u8);
    for _ in 0..2 {
        if !rows.present() {
            break;
        }
        if !rows.prepare(&mut host) {
            assert!(!rows.present());
            println!("reset");
            break;
        }
        assert!(rows.prepare(&mut host));
        let loan = rows.pixels().unwrap();
        println!("charge {}", loan.plan_bytes());
        // One synthetic byte. Poison scratch before every repeat read.
        unsafe {
            let scratch = loan.scratch();
            assert!(!scratch.is_null());
            *scratch = 0;
            assert_eq!(loan.band(7, 1), scratch.cast_const());
            assert_eq!(*scratch, 73);
        }
        if case == "retained" {
            break;
        }
        let discarded = rows.discard();
        println!("discard {}", discarded as u8);
        if !discarded {
            break;
        }
        assert_eq!(rows.pixels().map_or(0, |p| p.plan_bytes()), 0);
    }
    assert_eq!(host.angle, 3);
    drop(rows);
    // Release any predecessor left in its caller after early rejection.
    unsafe {
        finish();
    }
}

fn main() {
    let native = std::env::args().nth(1).unwrap() == "native";
    for case in [
        "current",
        "layer",
        "once",
        "retained",
        "network",
        "suspended",
        "stale",
        "network-stale",
        "inline",
        "hint",
        "popup",
        "null",
        "empty",
        "capacity",
        "describe",
        "missing",
        "generation",
        "acquire",
        "record",
        "dialog-fail",
        "parent-fail",
        "digest",
        "second-fail",
    ] {
        exercise(native, case, 0);
    }
    for deny in 1..=16 {
        exercise(native, "layer", deny);
    }
}
