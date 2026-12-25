//! A press of Back always leaves the File Transfer and Calibre pages. This runs
//! the page loops with a model of the driver poll, the SDK debounce and a clock.
use xp_ui::{
    model::{Input, BACK, CONFIRM, POWER},
    network::{
        calibre,
        leave::{gives_way, Inherited, Look},
        web,
    },
};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Page {
    Hotspot,
    Joined,
    Calibre,
}
const PAGES: [Page; 3] = [Page::Hotspot, Page::Joined, Page::Calibre];
impl Page {
    /// Pump steps of an undisturbed pass.
    fn steps(self) -> u64 {
        if self == Page::Calibre {
            80
        } else {
            500
        }
    }
}

/// InputManager::update: a new state counts after more than 5 ms.
#[derive(Default)]
struct Debounce {
    last: u32,
    since: u64,
    frame: Input,
}
impl Debounce {
    fn update(&mut self, now: u64, raw: u32) {
        let held = self.frame.held;
        self.frame = Input {
            held,
            now_ms: now as u32,
            ..Input::default()
        };
        if raw != self.last {
            self.last = raw;
            self.since = now;
        }
        if now - self.since > 5 && raw != held {
            self.frame.pressed = raw & !held;
            self.frame.released = held & !raw;
            self.frame.held = raw;
        }
    }
}

struct Device {
    page: Page,
    /// Microseconds.
    now: u64,
    step: u64,
    /// Button, first and last moment.
    press: (u32, u64, u64),
    input: Debounce,
    look: Look,
    back: Inherited,
    exits: u32,
    polls: u32,
}
impl Device {
    fn ms(&self) -> u64 {
        self.now / 1000
    }
    fn raw(&self) -> u32 {
        let (button, down, up) = self.press;
        if (down..up).contains(&self.now) {
            button
        } else {
            0
        }
    }
    fn poll(&mut self) {
        self.polls += 1;
        self.input.update(self.ms(), self.raw());
    }
    /// The binding in transfer.rs. A raw sample names no other button while power is down.
    fn give_way(&mut self) -> u32 {
        let raw = self.raw();
        (self.look.due(self.ms() as u32)
            && gives_way(raw & POWER == 0 && raw != 0, self.input.frame.held))
        .into()
    }
}
impl web::Effects for Device {
    fn call(&mut self, operation: web::Call, _: u32) -> u32 {
        // Numbers, so that this file also builds with an older page loop.
        match operation as u32 {
            0 => self.ms() as u32,
            15 => {
                self.exits += 1;
                0
            }
            28 | 35 => 1,
            32 => -50_i32 as u32,
            36 => {
                self.poll();
                0
            }
            37 => self.back.leaves(&self.input.frame).into(),
            40 => {
                self.now += self.step;
                0
            }
            53 => self.give_way(),
            _ => 0,
        }
    }
    fn publish(&mut self, _: &web::State) {}
}
impl calibre::Effects for Device {
    fn call(&mut self, operation: calibre::Call, _: u32) -> u32 {
        match operation as u32 {
            0 => self.ms() as u32,
            11 => 1,
            12 => {
                self.now += self.step;
                0
            }
            15 => u32::from(self.input.frame.pressed & BACK != 0),
            17 => {
                self.exits += 1;
                0
            }
            21 => self.give_way(),
            _ => 0,
        }
    }
    fn publish(&mut self, _: &calibre::State, _: u32) {}
    fn upload(&mut self) -> calibre::Upload {
        calibre::Upload::default()
    }
}

#[derive(Clone, Copy)]
struct Case {
    page: Page,
    button: u32,
    /// Milliseconds.
    down: u64,
    length: u64,
    /// Microseconds of one pump step and of the driver outside the page.
    step: u64,
    driver: u64,
    /// The button was accepted before the server started.
    inherited: bool,
}
/// Runs until two passes after the press and returns the exits.
fn run(case: Case) -> Device {
    let up = (case.down + case.length) * 1000;
    let held = if case.inherited { case.button } else { 0 };
    let mut device = Device {
        page: case.page,
        now: 0,
        step: case.step,
        press: (case.button, case.down * 1000, up),
        input: Debounce {
            last: held,
            ..Debounce::default()
        },
        look: Look::new(0),
        back: Inherited::new(held),
        exits: 0,
        polls: 0,
    };
    device.input.frame.held = held;
    let mut web = web::State {
        phase: web::Phase::Running as u8,
        is_ap: u8::from(device.page == Page::Hotspot),
        ..Default::default()
    };
    let mut calibre = calibre::State {
        phase: calibre::Phase::Running as u8,
        ..Default::default()
    };
    let end = up + 2 * case.page.steps() * case.step + 100_000;
    while device.now < end && device.exits == 0 {
        device.now += case.driver / 3;
        device.poll();
        device.look = Look::new(device.ms() as u32);
        if case.page == Page::Calibre {
            let input = device.input.frame;
            calibre.run(&mut device, 2, input, false);
        } else {
            web.run(&mut device, 2, 0);
        }
        device.now += case.driver - case.driver / 3;
    }
    device
}
/// Presses lost and tried, with the start moved over a whole pass.
fn sweep(page: Page, length: u64, step: u64, driver: u64) -> (u32, u32) {
    let pass = (page.steps() * step + driver) / 1000;
    let mut lost = 0;
    for phase in 0..=pass {
        let device = run(Case {
            page,
            button: BACK,
            down: phase,
            length,
            step,
            driver,
            inherited: false,
        });
        assert!(device.exits <= 1);
        lost += u32::from(device.exits == 0);
    }
    (lost, pass as u32 + 1)
}

#[test]
fn every_press_of_back_leaves_the_page_once() {
    let mut failed = Vec::new();
    for page in PAGES {
        for driver in [1000, 1500, 6000] {
            for length in [60, 70, 80, 100, 150, 250, 400] {
                let (lost, all) = sweep(page, length, 1000, driver);
                if lost != 0 {
                    failed.push(format!(
                        "{page:?} {length} ms, driver {driver} us: {lost} of {all}"
                    ));
                }
            }
        }
    }
    assert!(failed.is_empty(), "lost presses:\n{}", failed.join("\n"));
}

/// Slow steps, for example a request in each of them. The page can look only
/// between two steps, so a shorter press is out of reach.
#[test]
fn slow_pump_steps_need_a_longer_press() {
    for (step, limit) in [(1000, 45), (5000, 60), (20_000, 60), (50_000, 120)] {
        for page in PAGES {
            let shortest = (1..=limit + 1)
                .rev()
                .take_while(|&length| sweep(page, length, step, 1500).0 == 0)
                .last();
            println!("{page:?}, {step} us steps: always caught from {shortest:?} ms");
            assert!(shortest.is_some_and(|length| length <= limit));
        }
    }
}

#[test]
fn nothing_else_leaves_the_page() {
    for page in PAGES {
        for (button, length) in [(BACK, 0), (CONFIRM, 100), (CONFIRM, 900), (POWER, 900)] {
            for down in 600..700 {
                let device = run(Case {
                    page,
                    button,
                    down,
                    length,
                    step: 1000,
                    driver: 1500,
                    inherited: false,
                });
                assert_eq!(device.exits, 0, "{page:?} button {button}");
            }
        }
    }
}

#[test]
fn the_back_that_closed_a_child_does_not_leave_the_page() {
    for page in PAGES {
        for length in 0..700 {
            let device = run(Case {
                page,
                button: BACK,
                down: 0,
                length,
                step: 1000,
                driver: 1500,
                inherited: true,
            });
            assert_eq!(device.exits, 0, "{page:?} {length} ms");
        }
    }
}

/// Power alone must not change when the input is polled.
#[test]
fn power_keeps_the_pass_length() {
    for page in PAGES {
        let polls = |length| {
            run(Case {
                page,
                button: POWER,
                down: 700,
                length,
                step: 1000,
                driver: 1500,
                inherited: false,
            })
        };
        let (held, idle) = (polls(600), polls(0));
        // The run with the hold is 600 ms longer.
        let per_second = |d: &Device| f64::from(d.polls) * 1e6 / d.now as f64;
        assert!((per_second(&held) / per_second(&idle) - 1.0).abs() < 0.1);
    }
}
