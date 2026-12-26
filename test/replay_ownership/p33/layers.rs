//! Appended to the shipping layers.rs. Fonts, plans, heap and panel are doubles.
//! `trace` repeats the steps of ../h8/cases.txt with the events of the native methods.
//! `own` covers what the native methods do not say: why a picture was refused.
use super::*;
use std::cell::Cell;

thread_local! {
    static QUIET: Cell<bool> = const { Cell::new(false) };
    // Blocks and font loads until the refused one. Zero refuses none.
    static DENY: Cell<usize> = const { Cell::new(0) };
    static DENY_SLOTS: Cell<usize> = const { Cell::new(0) };
}
macro_rules! event {
    ($($t:tt)*) => { if !QUIET.get() { print!($($t)*) } };
}
/// Count one request that can be refused.
pub fn refused() -> bool {
    let left = DENY.get();
    DENY.set(left.saturating_sub(1));
    left == 1
}
pub fn array(bytes: usize) -> bool {
    let slots = bytes / size_of::<usize>() - 1;
    event!(" slots{slots}");
    refused() || DENY_SLOTS.get() == slots
}

static O: u8 = b'O';
static P: u8 = b'P';
static A: [u8; 2] = *b"A\0";
static B: [u8; 2] = *b"B\0";
static R: [u8; 2] = *b"R\0";
const BOX: [i32; 4] = [8, 80, 16, 2];
unsafe fn key(raw: *const u8) -> char {
    (*raw).into()
}

#[derive(Default)]
struct Draw {
    id: u32,
}
impl Draw {
    fn draw(&mut self, key: char, n: i16) {
        event!(" {key}{n}");
        self.id = (self.id.wrapping_mul(31).wrapping_add(key as u32))
            .wrapping_mul(65537)
            .wrapping_add(n as u16 as u32);
    }
}
impl Plan for Box<Draw> {
    fn bytes(&self) -> usize {
        16
    }
    fn signature(&self, seed: u32) -> u32 {
        (seed ^ self.id).wrapping_mul(16777619)
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Uc8253,
    Uc8279d,
    Uc8279,
}
struct Host<'a> {
    kind: Kind,
    mode: &'a str,
    strip: Vec<u8>,
    source: *mut Frame<Host<'a>>,
    window: [u32; 2],
    windows: Vec<(u8, u32, u32)>,
}
impl Ports for Host<'_> {
    type Plan = Box<Draw>;
    fn panel(&self) -> Panel {
        let x4 = self.kind == Kind::Uc8279;
        Panel {
            height: if x4 { 480 } else { 528 },
            stride: if x4 { 100 } else { 99 },
            forward: x4,
        }
    }
    fn pixels(&self) -> bool {
        self.kind == Kind::Uc8279d
    }
    fn windowed(&self) -> bool {
        self.mode != "rotated" && self.kind != Kind::Uc8279
    }
    fn strip(&self) -> *mut u8 {
        self.strip.as_ptr().cast_mut()
    }
    unsafe fn replay(&self, plan: &Box<Draw>, out: *mut u8, first: usize, rows: usize) -> bool {
        if self.mode == "paintFail" || (self.mode == "stripFail" && first == 160) {
            return false;
        }
        for b in core::slice::from_raw_parts_mut(out, rows * self.panel().stride) {
            *b = if plan.id < 16 {
                (first / ROWS) as u8 ^ plan.id as u8
            } else {
                b.wrapping_mul(31).wrapping_add(plan.id as u8)
            };
        }
        true
    }
    unsafe fn record(
        &mut self,
        entry: &Entry,
        budget: usize,
        partial: &mut bool,
    ) -> Result<Box<Draw>, Refusal> {
        event!(" plan{budget}");
        let sd = self.mode != "resident";
        if sd {
            event!(" begin");
        }
        if budget < 16 || self.mode == "deny" || refused() {
            if sd {
                event!(" end");
            }
            return Err(Refusal::Memory);
        }
        event!(" {}", if sd { "header" } else { "pin" });
        let mut plan = Box::<Draw>::default();
        match *entry {
            Entry::Message(text, n) => {
                event!(" measure{}", key(text));
                plan.draw(key(text), 0);
                if n != NO_BAR {
                    let [x, y, w, h] = BOX;
                    event!(" bar{x},{y},{w},{h}");
                    plan.draw('F', n);
                }
            }
            Entry::Options(widget, n) => plan.draw(key(widget.cast()), n),
            Entry::Saved(copy, n) => plan.draw((*copy.cast::<Copied>()).live(), n),
        }
        if !sd {
            event!(" unpin");
            return Ok(plan);
        }
        let over = self.mode == "bookmarks"
            || (self.mode == "settings" && matches!(entry, Entry::Options(..)));
        event!(" load{} end", if over { 2 } else { 1 });
        *partial |= self.mode == "degraded" || self.mode == "short";
        if self.mode == "short" {
            // Another glyph was missing than in the picture of the receipt.
            plan.id ^= 1;
        }
        if self.mode == "reload" || refused() {
            return Err(Refusal::Memory);
        }
        Ok(plan)
    }
    unsafe fn bounds(&mut self, message: *const u8) -> [i32; 4] {
        let sd = self.mode != "resident";
        let (begin, end) = if sd { (" begin", " end") } else { ("", "") };
        event!("{begin} measure{}{end}", key(message));
        BOX
    }
    unsafe fn install(&mut self, source: *mut Frame<Self>) -> Result<(), Refusal> {
        event!(" install");
        match self.mode {
            "refuse" => return Err(Refusal::Display),
            "moved" => return Err(Refusal::Stale),
            _ => {}
        }
        self.source = source;
        self.window = [0; 2];
        Ok(())
    }
    unsafe fn detach(&mut self) {
        event!(" detach");
        self.source = ptr::null_mut();
    }
    unsafe fn window(&mut self, screen: u8, plan: &Box<Draw>, seed: u32) {
        event!(" window{screen}/0/{}/{seed}", plan.id);
        self.windows.push((screen, plan.id, seed));
        if self.mode != "noHistory" {
            self.window = [7, 8];
        }
    }
    fn forget_window(&mut self) {
        self.window[0] = 0;
    }
    unsafe fn geometry(&mut self, widget: Raw) {
        event!(" geometry{}", key(widget.cast()));
    }
    unsafe fn flash(&self, message: *const u8) -> bool {
        !ptr::eq(message, R.as_ptr())
    }
}

/// The panel reads its bands. The two modes lose the end of the transfer.
unsafe fn refresh(frame: *mut Frame<Host<'_>>) {
    let host = &(*frame).ports;
    let [previous, current] = host.window;
    event!(" refresh{previous}/{}", u8::from(current != 0));
    assert!(ptr::eq(host.source, frame));
    let (panel, strip, mode) = (host.panel(), host.strip(), host.mode);
    let bands = match mode {
        "partial" => 1,
        "incomplete" => 5,
        _ => 9,
    };
    for (y, n) in panel.bands().take(bands) {
        assert!((*frame).feed(strip, y, n));
    }
}

fn frame<'a>(kind: Kind, mode: &'a str) -> Frame<Host<'a>> {
    let stride = if kind == Kind::Uc8279 { 100 } else { 99 };
    let ports = Host {
        kind,
        mode,
        strip: vec![0; stride * ROWS],
        source: ptr::null_mut(),
        window: [0; 2],
        windows: Vec::new(),
    };
    // Two 16-byte plans and both arrays cost 88 bytes on this host.
    let underlay = match mode {
        "exact" => (BUDGET - 88) as u16,
        "over" => (BUDGET - 87) as u16,
        _ => 0,
    };
    let id = u32::from(mode == "other");
    Frame::new(
        ports,
        Stack::new(Box::new(Draw { id }), mode == "invert", underlay),
        mode == "wire",
        mode == "prefix",
    )
}
unsafe fn show(kind: Kind, mode: &str) -> Result<Option<Receipt>, Refusal> {
    let mut frame = frame(kind, mode);
    let raw = ptr::from_mut(&mut frame);
    let shown = frame.show(3, None, || refresh(raw));
    frame.detach();
    shown
}
/// One replay of the kept list. A refused step returns its reason.
unsafe fn step(
    receipt: &mut Receipt,
    kind: Kind,
    mode: &str,
    op: &str,
    n: i32,
) -> Result<(), Refusal> {
    let publish = mode != "private";
    let mut frame = frame(kind, mode);
    if mode == "unchecked" {
        frame.deferred = true;
    } else {
        frame.reproduce(receipt)?;
    }
    if op == "detach" {
        frame.restore(receipt, publish)?;
        let (host, stack) = frame.into_parts();
        let strip = host.strip();
        let painted = stack.paint(host.panel(), strip, 0, 1, |_, _, _| true, |p, out, y, n| {
            host.replay(p, out, y, n)
        });
        assert!(painted);
        event!(" frozen{}/{}", stack.bytes(), *strip);
        return Ok(());
    }
    event!(" visit");
    if op == "read" || mode == "readFirst" {
        let strip = frame.ports.strip();
        let read = frame.read(receipt, publish, strip, 0, 1);
        event!(" read{}", u8::from(read.is_ok()));
        if read.is_err() || op == "read" {
            return read;
        }
    }
    let mut bounds = BOX;
    if let Some(i) = ["x", "y", "width", "height"].iter().position(|s| *s == mode) {
        bounds[i] += 1;
    }
    let request = match op {
        "O" => Request::Options((&raw const O).cast(), n as i16),
        "P" => Request::Options((&raw const P).cast(), n as i16),
        "A" => Request::Message(A.as_ptr()),
        "B" => Request::Message(B.as_ptr()),
        "R" => Request::Message(R.as_ptr()),
        "progress" => Request::Progress(&bounds, n),
        _ => panic!("unknown operation {op}"),
    };
    let raw = ptr::from_mut(&mut frame);
    let shown = frame
        .raise(receipt, &request, publish)
        .and_then(|next| frame.submit(receipt, &next, || refresh(raw)));
    if shown == Ok(true) && publish {
        event!(" publish");
    }
    event!(
        " checked{} used{}",
        frame.checked.map_or(-1, i32::from),
        frame.stack.bytes()
    );
    if mode == "oom" {
        let slots = frame.stack.plans.slots();
        event!(" kept{}", slots.first().and_then(Option::as_ref).map_or(0, |p| p.id));
    }
    frame.detach();
    shown.map(drop)
}

fn trace() {
    let mut saved = Receipt::default();
    let mut kind = Kind::Uc8253;
    for line in std::io::stdin().lines() {
        let line = line.unwrap();
        let fields: Vec<_> = line.split_whitespace().collect();
        let [op, n, mode] = fields[..] else { panic!("{line}") };
        let n: i32 = n.parse().unwrap();
        print!("{line}");
        DENY_SLOTS.set(if mode == "oom" { 2 } else { 0 });
        let ok = unsafe {
            if op == "reset" {
                kind = match mode {
                    "x4" => Kind::Uc8279,
                    "pixel" => Kind::Uc8279d,
                    _ => Kind::Uc8253,
                };
                QUIET.set(true);
                saved = show(kind, "").unwrap().unwrap();
                QUIET.set(false);
                saved.windows = n != 0;
                true
            } else {
                match mode {
                    "bad" => saved.popup_digest ^= 1,
                    "stale" => saved.digest ^= 1,
                    _ => {}
                }
                step(&mut saved, kind, mode, op, n).is_ok()
            }
        };
        print!(" -> {}", u8::from(ok));
        for popup in saved.popups {
            let (key, n) = match popup {
                None => ('-', NO_BAR),
                Some(Entry::Message(text, n)) => (unsafe { key(text) }, n),
                Some(Entry::Options(widget, n)) => (unsafe { key(widget.cast()) }, n),
                Some(Entry::Saved(..)) => unreachable!(),
            };
            print!(" {key}{n}");
        }
        println!(" {} {} {}", saved.digest, saved.popup_digest, u8::from(saved.windows));
    }
}

/// A copied widget. A read after its release is caught.
struct Copied {
    key: char,
}
struct Owner(*mut Copied);
impl Copied {
    fn live(&self) -> char {
        assert_ne!(self.key, 'x', "a released copy was painted");
        self.key
    }
}
thread_local!(static COPIES: Cell<i32> = const { Cell::new(0) });
impl Owner {
    unsafe fn of(widget: Raw) -> Option<Self> {
        if refused() {
            return None;
        }
        COPIES.set(COPIES.get() + 1);
        let key = key(widget.cast());
        Some(Self(Box::into_raw(Box::new(Copied { key }))))
    }
}
impl Saved for Owner {
    fn raw(&self) -> Raw {
        self.0.cast_const().cast()
    }
}
impl Drop for Owner {
    fn drop(&mut self) {
        COPIES.set(COPIES.get() - 1);
        // The block stays reserved, so a late read finds the mark.
        unsafe { (*self.0).key = 'x' };
    }
}

fn same(a: &Receipt, b: &Receipt) -> bool {
    let popup = |p: &Option<Entry>| match *p {
        None => (0, ptr::null(), 0),
        Some(Entry::Message(p, n)) => (1, p, n),
        Some(Entry::Options(p, n)) => (2, p.cast(), n),
        Some(Entry::Saved(p, n)) => (3, p.cast(), n),
    };
    (a.digest, a.popup_digest, a.commands, a.partial, a.windows, a.popups.map(|p| popup(&p)))
        == (b.digest, b.popup_digest, b.commands, b.partial, b.windows, b.popups.map(|p| popup(&p)))
}

/// Show a list, two popups, keep the options and lend the kept picture twice.
unsafe fn life(kind: Kind) -> Result<(), Refusal> {
    let mut receipt = show(kind, "")?.unwrap();
    for (op, n) in [("O", 1), ("O", 2), ("A", 0), ("progress", 40)] {
        let before = receipt;
        let result = step(&mut receipt, kind, "", op, n);
        if result.is_err() {
            assert!(same(&before, &receipt), "a refusal changed the receipt");
        }
        result?;
    }
    let live = receipt;
    let mut kept = receipt.keep(|w| Owner::of(w))?;
    assert_eq!(COPIES.get(), 1);
    assert!(matches!(kept.receipt.popups[0], Some(Entry::Saved(_, 2))));
    for op in ["read", "detach"] {
        step(&mut kept.receipt, kind, "", op, 0)?;
    }
    // The copy gives back the picture of the live widget.
    assert_eq!(kept.receipt.popup_digest, live.popup_digest);
    Ok(())
}

// Frozen ListBandPresentation::reservePopupPlans charges the old and new
// arrays together. A failed growth must not evict the first label.
fn viewer_slots() {
    let mut plans: Plans<Box<Draw>> = Plans::None;
    let first = array_bytes::<Box<Draw>>(1);
    let both = array_bytes::<Box<Draw>>(2);
    assert_eq!(plans.replace(0, 40), Ok(BUDGET - first - 40));
    plans.slots_mut()[0] = Some(Box::new(Draw { id: 7 }));
    let exact = BUDGET - first - 16 - both;
    assert_eq!(plans.replace(1, exact + 1), Err(Refusal::Memory));
    DENY_SLOTS.set(2);
    assert_eq!(plans.replace(1, exact), Err(Refusal::Memory));
    DENY_SLOTS.set(0);
    assert_eq!(plans.slots().len(), 1);
    assert_eq!(plans.replace(1, exact), Ok(first));
    assert_eq!(plans.slots()[0].as_ref().unwrap().id, 7);
    plans.slots_mut()[1] = Some(Box::new(Draw { id: 9 }));
    assert_eq!(plans.replace(2, 0), Err(Refusal::Memory));
    assert_eq!(plans.replace(1, 0), Ok(BUDGET - both - 16));
    plans.slots_mut()[1] = Some(Box::new(Draw { id: 11 }));
    let scene = Stack::recorded(Box::new(Draw::default()), plans);
    assert_eq!(scene.bytes(), both + 3 * 16);
    assert_eq!(
        scene.popups().map(|p| p.unwrap().id).collect::<Vec<_>>(),
        [7, 11]
    );
}

fn own() {
    QUIET.set(true);
    viewer_slots();
    let kinds = [Kind::Uc8253, Kind::Uc8279d, Kind::Uc8279];
    unsafe {
        for kind in kinds {
            // Refuse each block, plan and font load in turn.
            let mut denied = 0;
            loop {
                DENY.set(denied + 1);
                let result = life(kind);
                let reached = DENY.get() == 0;
                DENY.set(0);
                assert_eq!(COPIES.get(), 0, "a copy was not released");
                if !reached {
                    result.unwrap();
                    break;
                }
                assert_eq!(result, Err(Refusal::Memory), "request {denied}");
                denied += 1;
            }
            // Steps: 3+3+3+3 for O, 5 with the lower layer and the wider array for A,
            // the copy, and both layers of the two replays.
            assert!(denied > 20, "only {denied} requests");

            let shown = show(kind, "").unwrap().unwrap();
            assert_eq!(shown.commands, 3);
            assert!(show(kind, "partial").unwrap().is_none());
            assert!(show(kind, "incomplete").unwrap().is_none());
            assert_eq!(show(kind, "refuse").err(), Some(Refusal::Display));
            assert_eq!(show(kind, "moved").err(), Some(Refusal::Stale));
            assert_eq!(show(kind, "paintFail").err(), Some(Refusal::Display));

            let mut with = shown;
            step(&mut with, kind, "", "O", 1).unwrap();
            let refuse = |receipt: &Receipt, mode: &str, op: &str, n| {
                let mut copy = *receipt;
                let reason = step(&mut copy, kind, mode, op, n).expect_err(mode);
                assert!(same(&copy, receipt), "{mode} {op} changed the receipt");
                reason
            };
            // The right picture is accepted. Another list or popup is not.
            step(&mut with, kind, "", "read", 0).unwrap();
            assert_eq!(refuse(&with, "other", "read", 0), Refusal::Changed);
            let mut wrong = with;
            wrong.popup_digest ^= 1;
            for op in ["read", "detach", "A"] {
                assert_eq!(refuse(&wrong, "", op, 0), Refusal::Changed);
            }
            wrong = with;
            wrong.popups[0] = Some(Entry::Options((&raw const O).cast(), 2));
            assert_eq!(refuse(&wrong, "", "read", 0), Refusal::Changed);
            // Only a short recording blames the memory for a mismatch.
            step(&mut with, kind, "prefix", "read", 0).unwrap();
            step(&mut with, kind, "degraded", "read", 0).unwrap();
            // The shown picture was short, so a complete recording may differ.
            let mut cut = show(kind, "prefix").unwrap().unwrap();
            step(&mut cut, kind, "", "O", 1).unwrap();
            assert_eq!(refuse(&cut, "other", "read", 0), Refusal::Memory);
            let mut cut = shown;
            step(&mut cut, kind, "degraded", "O", 1).unwrap();
            assert_eq!(refuse(&cut, "other", "read", 0), Refusal::Memory);
            let mut short = with;
            short.digest ^= 1;
            assert_eq!(refuse(&short, "prefix", "read", 0), Refusal::Memory);
            assert_eq!(refuse(&with, "short", "read", 0), Refusal::Memory);
            // Each remaining reason.
            assert_eq!(refuse(&with, "over", "A", 0), Refusal::Memory);
            assert_eq!(refuse(&with, "moved", "A", 0), Refusal::Stale);
            assert_eq!(refuse(&with, "refuse", "A", 0), Refusal::Display);
            assert_eq!(refuse(&with, "", "progress", 1), Refusal::Request);
            step(&mut with, kind, "", "A", 0).unwrap();
            assert_eq!(refuse(&with, "", "B", 0), Refusal::Request);
            assert_eq!(refuse(&with, "", "P", 0), Refusal::Request);
            assert_eq!(refuse(&with, "x", "progress", 1), Refusal::Request);
            // A copy is not the live widget, so the widget takes a layer of its own.
            let mut kept = shown;
            step(&mut kept, kind, "", "O", 1).unwrap();
            let mut kept = kept.keep(|w| Owner::of(w)).ok().unwrap();
            step(&mut kept.receipt, kind, "", "O", 1).unwrap();
            assert_eq!(kept.receipt.count(), 2);
        }
        // The list window takes the column history of its own screen.
        for (mode, inverted) in [("", 0), ("wire", 1), ("invert", 1)] {
            let mut frame = frame(Kind::Uc8253, mode);
            let raw = ptr::from_mut(&mut frame);
            let receipt = frame.show(3, Some(2), || refresh(raw)).unwrap().unwrap();
            assert!(receipt.windows);
            assert_eq!(frame.ports.windows, [(2, 0, SEED ^ inverted)]);
            frame.detach();
        }
        for (kind, mode) in [(Kind::Uc8279, ""), (Kind::Uc8253, "rotated")] {
            let mut frame = frame(kind, mode);
            let raw = ptr::from_mut(&mut frame);
            assert!(!frame.show(3, Some(2), || refresh(raw)).unwrap().unwrap().windows);
            assert!(frame.ports.windows.is_empty());
            frame.detach();
        }
        // The digest describes the picture and not the polarity of the wire.
        let digest = |mode| show(Kind::Uc8279d, mode).unwrap().unwrap().digest;
        assert_eq!(digest("wire"), digest(""));
        let mut strips = ["", "wire"].map(|mode| {
            let mut frame = frame(Kind::Uc8279d, mode);
            let raw = ptr::from_mut(&mut frame);
            frame.show(3, None, || refresh(raw)).unwrap();
            frame.detach();
            frame.into_parts().0.strip
        });
        strips[1].iter_mut().for_each(|b| *b = !*b);
        assert_eq!(strips[0], strips[1]);
        // The feed refuses a wrong strip, order, size and position.
        let mut frame = frame(Kind::Uc8253, "");
        let raw = ptr::from_mut(&mut frame);
        frame
            .show(3, None, || {
                let strip = (*raw).ports.strip();
                assert!(!(*raw).feed(strip.add(1), 480, 48));
                assert!(!(*raw).feed(strip, 400, 80));
                assert!((*raw).feed(strip, 480, 48));
                assert!(!(*raw).feed(strip, 400, 0) && !(*raw).feed(strip, 400, 81));
                assert!(!(*raw).feed(strip, 460, 80));
            })
            .unwrap();
        frame.detach();
    }
    QUIET.set(false);
    println!("Matched the reason of each refused picture");
}

pub fn run() {
    if std::env::args().nth(1).as_deref() == Some("own") {
        own()
    } else {
        trace()
    }
}
