//! cases.txt supplies one operation, signed operand and setup or fault per line.
//! A and B are flash labels, R is borrowed RAM. O and P are distinct widgets.
//! Each step rebuilds from the last receipt, including after a refused update.
use collector::loans;
#[allow(dead_code)]
#[path = "../h6/bands.rs"]
mod bands;
mod list;
#[allow(dead_code)]
#[path = "../h7/options.rs"]
mod options;
use bands::*;
use list::*;

const BOX: Rect = [8, 80, 16, 2];
const OFFSET: u32 = 2166136261;

#[derive(Default)]
struct Draw {
    id: u32,
    bytes: usize,
    change: Option<i32>,
    fail: Option<PaintFailure>,
}
#[derive(PartialEq)]
enum PaintFailure {
    All,
    Strip(usize),
}
impl Plan for Draw {
    fn signature(&self, seed: u32) -> u32 {
        (seed ^ self.id).wrapping_mul(16777619)
    }
    fn bytes(&self) -> usize {
        self.bytes
    }
    fn replay(&mut self, first: usize, pixels: &mut [u8]) -> bool {
        if self.fail == Some(PaintFailure::Strip(first)) || self.fail == Some(PaintFailure::All) {
            return false;
        }
        if self.id == 0 {
            pixels.fill((first / ROWS) as u8);
            if let Some(index) = self.change {
                print!(" strip{first}");
                if first == 80 && index >= 0 {
                    pixels[index as usize] ^= 1;
                }
            }
        } else {
            for b in pixels {
                *b = b.wrapping_mul(31).wrapping_add(self.id as u8);
            }
        }
        true
    }
}
impl Draw {
    fn draw(&mut self, key: char, n: i16) {
        print!(" {key}{n}");
        self.id = self
            .id
            .wrapping_mul(31)
            .wrapping_add(key as u32)
            .wrapping_mul(65537)
            .wrapping_add(n as u16 as u32);
    }
    fn bar(&mut self, [x, y, w, h]: Rect, n: i16) {
        print!(" bar{x},{y},{w},{h}");
        self.draw('F', n);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum PanelKind {
    Uc8253,
    Uc8279d,
    Uc8279,
}
struct Host<'a> {
    kind: PanelKind,
    mode: &'a str,
}
impl Host<'_> {
    fn pixel(&self) -> bool {
        self.kind == PanelKind::Uc8279d
    }
    fn publish(&self) -> bool {
        self.mode != "private"
    }
    fn eligible(&self, next: Entry) -> bool {
        matches!(next, Entry::Option(..) | Entry::Message('A' | 'B', _))
    }
    fn reserve(&self, n: usize) -> bool {
        print!(" slots{n}");
        n != 2 || self.mode != "oom"
    }
    fn measure(&self, key: char) -> Rect {
        if self.mode != "resident" {
            print!(" begin");
        }
        print!(" measure{key}");
        if self.mode != "resident" {
            print!(" end");
        }
        BOX
    }
    fn record(&self, entries: &[Entry], budget: usize) -> Option<Draw> {
        print!(" plan{budget}");
        let sd = self.mode != "resident";
        if sd {
            print!(" begin");
        }
        if budget < 16 || self.mode == "deny" {
            if sd {
                print!(" end");
            }
            return None;
        }
        print!(" {}", if sd { "header" } else { "pin" });
        let mut plan = Draw {
            bytes: 16,
            ..Draw::default()
        };
        for &entry in entries {
            match entry {
                Entry::Message(key, n) => {
                    print!(" measure{key}");
                    plan.draw(key, 0);
                    if n != i16::MIN {
                        plan.bar(BOX, n);
                    }
                }
                Entry::Bar(rect, n) => plan.bar(rect, n),
                Entry::Option(key, n) => plan.draw(*key, n),
            }
        }
        if sd {
            let over = self.mode == "bookmarks"
                || (self.mode == "settings" && matches!(entries, [Entry::Option(..)]));
            print!(" load{} end", if over { 2 } else { 1 });
            if self.mode == "reload" {
                return None;
            }
        } else {
            print!(" unpin");
        }
        Some(plan)
    }
    fn replay(&self) -> Replay {
        let panel = if self.kind == PanelKind::Uc8279 {
            Panel {
                height: 480,
                stride: 100,
                forward: true,
            }
        } else {
            Panel {
                height: 528,
                stride: 99,
                forward: false,
            }
        };
        let fail = match self.mode {
            "paintFail" => Some(PaintFailure::All),
            "stripFail" => Some(PaintFailure::Strip(160)),
            _ => None,
        };
        let list = Draw {
            bytes: 16,
            fail,
            ..Draw::default()
        };
        let frame = Frozen {
            panel,
            plans: Plans {
                list,
                popups: Box::default(),
                underlay: None,
                invert: self.mode == "invert",
            },
            scratch: vec![0; panel.stride * ROWS].into(),
        };
        let feed = Feed {
            frame,
            wire_inverted: self.mode == "wire",
            uc8279d: self.pixel(),
            preview: false,
            calls: 0,
            completed: 0,
            value: 0,
            operations: false,
        };
        let parent = match self.mode {
            "exact" => 24488,
            "over" => 24489,
            _ => 0,
        };
        Replay {
            feed,
            checked: None,
            deferred: true,
            parent,
        }
    }
    fn columns(&self, screen: Screen, history: bool, id: u32, base: u32) -> bool {
        let seed = OFFSET ^ base ^ u32::from(matches!(self.mode, "wire" | "invert"));
        print!(" window{}/{}/{id}/{seed}", screen as u8, history as u8);
        self.mode != "noHistory"
    }
    fn can_window(&self) -> bool {
        self.mode != "rotated" && self.kind != PanelKind::Uc8279
    }
    fn transfer(
        &self,
        feed: &mut Feed<Draw>,
        window: Option<(u32, u32)>,
        append: bool,
        next: Entry,
    ) -> Option<(u32, bool)> {
        if !feed.frame.prime()
            || !feed.install(
                1,
                1,
                feed.wire_inverted,
                || {
                    print!(" install");
                    (self.mode != "refuse").then_some(1)
                },
                || unreachable!(),
            )
        {
            return None;
        }
        let current = window.is_some_and(|(base, id)| {
            self.can_window() && self.columns(Screen::Popup, false, id, base)
        });
        let previous = if current && !append { 7 } else { 0 };
        if let Entry::Option(widget, _) = next {
            print!(" geometry{widget}");
        }
        print!(" refresh{previous}/{}", current as u8);
        let panel = feed.frame.panel;
        for (y, n) in panel.bands() {
            feed.read(feed.frame.scratch.as_ptr(), y, n).unwrap();
            if self.mode == "partial" {
                break;
            }
        }
        Some((
            feed.value,
            feed.completed == panel.height && self.mode != "incomplete",
        ))
    }

    fn run(&self, r: &mut Receipt, op: &str, n: i32) -> Option<()> {
        let mode = self.mode;
        let mut replay = self.replay();
        let f = &mut replay.feed.frame;
        match op {
            "reset" => {
                let base = f.plans.signature(self.pixel(), None).unwrap_or_else(|| {
                    f.panel
                        .bands()
                        .fold(0, |h, (y, n)| digest(h, f.band(y, n).unwrap()))
                });
                *r = Receipt {
                    base,
                    windows: n != 0,
                    ..Receipt::default()
                };
                return Some(());
            }
            "clear" => {
                if mode != "wrong" {
                    r.clear(|empty| {
                        assert!(empty.layers.iter().all(Option::is_none));
                        print!(" restore");
                        mode != "fail"
                    });
                }
                return Some(());
            }
            "window" => {
                if self.can_window() {
                    if mode != "home" {
                        r.windows = true;
                    }
                    match mode {
                        "underlay" => {
                            self.columns(Screen::Underlay, false, 0, 0);
                        }
                        "direct" => {
                            self.columns(Screen::Toolbar, true, 42, 0);
                        }
                        "actions" | "dialog" | "raster" => {
                            let mut actions = self.replay();
                            for (i, key) in ['A', 'B'].into_iter().enumerate() {
                                actions.capture(i, &[Entry::Message(key, i16::MIN)], self)?;
                            }
                            f.plans.list.id = 42;
                            if mode == "dialog" {
                                replay.capture(0, &[Entry::Option(&O, 3)], self)?;
                            }
                            if mode != "raster" {
                                let (id, base) = replay.toolbar(&actions);
                                self.columns(Screen::Toolbar, true, id, base);
                            }
                        }
                        _ => {
                            self.columns(Screen::List, true, 0, 0);
                        }
                    }
                }
                let f = &replay.feed.frame;
                print!(
                    " home{}",
                    if self.pixel() {
                        f.plans.list.signature(OFFSET ^ u32::from(f.plans.invert))
                    } else {
                        0
                    }
                );
                return Some(());
            }
            "outside" => {
                if self.kind != PanelKind::Uc8279 || matches!(mode, "popup" | "unrecorded") {
                    return None;
                }
                let previous = if mode != "wrong" && r.layers[0].is_none() {
                    r.digest
                } else {
                    0
                };
                f.plans.list.change = Some(n);
                r.digest = if mode == "invalid" {
                    0
                } else {
                    outside(f, [8, 80, 16, 2]).unwrap_or(0)
                };
                if r.digest == 0 && !f.prime() {
                    print!(" abandon");
                }
                return (r.digest != 0 && r.digest == previous).then_some(());
            }
            "bar" => {
                return replay.capture(
                    0,
                    &[
                        Entry::Bar([17, 18, 91, 23], n as i16),
                        Entry::Message('B', i16::MIN),
                    ],
                    self,
                )
            }
            _ => {}
        }
        if mode == "bad" {
            r.digest ^= 1;
        }
        if mode == "stale" {
            r.base ^= 1;
        }
        if mode != "unchecked" {
            if !f.check(r.base, self.pixel(), None) {
                return None;
            }
            replay.checked = Some(0);
        }
        if op == "detach" {
            replay.restore(r, self)?;
            let mut frozen = replay.feed.detach()?;
            let bytes = frozen.plans.charge();
            print!(" frozen{bytes}/{}", frozen.band(0, 1)?[0]);
            return Some(());
        }
        print!(" visit");
        if op == "read" || mode == "readFirst" {
            let ok = replay.restore(r, self).is_some() && replay.feed.frame.band(0, 1).is_some();
            print!(" read{}", ok as u8);
            if !ok || op == "read" {
                return ok.then_some(());
            }
        }
        static O: char = 'O';
        static P: char = 'P';
        let request = match op {
            "O" => Request::Option(&O, n as i16),
            "P" => Request::Option(&P, n as i16),
            "A" | "B" | "R" => Request::Message(op.chars().next().unwrap()),
            "progress" => {
                let mut rect = BOX;
                if let Some(i) = ["x", "y", "width", "height"]
                    .iter()
                    .position(|&s| s == mode)
                {
                    rect[i] += 1;
                }
                Request::Progress(rect, n)
            }
            _ => panic!("unknown operation {op}"),
        };
        let result = replay.submit(r, request, self);
        print!(
            " checked{} used{}",
            replay.checked.map_or(-1, |i| i as i32),
            replay.used()
        );
        if mode == "oom" {
            print!(
                " kept{}",
                replay.feed.frame.plans.popups.first().map_or(0, |p| p.id)
            );
        }
        if result.is_some() {
            print!(" detach");
        }
        result
    }
}

fn main() {
    let mut saved = Receipt::default();
    let mut kind = PanelKind::Uc8253;
    for line in std::io::stdin().lines() {
        let line = line.unwrap();
        let mut fields = line.split_whitespace();
        let op = fields.next().unwrap();
        let n = fields.next().unwrap().parse().unwrap();
        let mode = fields.next().unwrap();
        if op == "reset" {
            kind = match mode {
                "x4" => PanelKind::Uc8279,
                "pixel" => PanelKind::Uc8279d,
                _ => PanelKind::Uc8253,
            };
        }
        print!("{line}");
        let ok = Host { kind, mode }.run(&mut saved, op, n).is_some();
        print!(" -> {}", ok as u8);
        for p in saved.layers {
            let (key, n) = match p {
                None => ('-', i16::MIN),
                Some(Entry::Message(k, v)) => (k, v),
                Some(Entry::Option(k, v)) => (*k, v),
                Some(Entry::Bar(..)) => unreachable!(),
            };
            print!(" {key}{n}");
        }
        println!(" {} {} {}", saved.base, saved.digest, saved.windows as u8);
    }
}
