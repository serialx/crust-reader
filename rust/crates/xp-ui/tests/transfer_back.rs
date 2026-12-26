#![forbid(unsafe_code)]
//! A press of Back always leaves the File Transfer and Calibre pages, and the power
//! button works there as on every other page. This runs the page loops and the power
//! and Home key classifiers with a model of the driver, the SDK debounce and a clock.
use xp_ui::{
    app::{
        input::{HomeAction, HomeBindings, HomeContact, HomeInput},
        power::Sample,
    },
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
    pressed_at: u64,
    released_at: u64,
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
            if self.frame.pressed != 0 {
                self.pressed_at = now;
            } else {
                self.released_at = now;
            }
        }
    }
    fn held_ms(&self, now: u64) -> u32 {
        let until = if self.frame.held != 0 {
            now
        } else {
            self.released_at
        };
        (until - self.pressed_at) as u32
    }
}

/// The settings that input_polled and the sleep decision read.
#[derive(Clone, Copy)]
struct Settings {
    short: u8,
    double: u8,
    /// None on a board without a Home key.
    home: Option<HomeBindings>,
}
impl Settings {
    const DEFAULT: Self = Self {
        short: 0,
        double: 0,
        home: None,
    };
    fn hold_limit(self) -> u32 {
        if self.short == 1 {
            10
        } else {
            400
        }
    }
}
/// What the driver does after its poll.
#[derive(PartialEq)]
enum Dispatch {
    Done,
    Sleep,
    Page,
}

struct Device {
    page: Page,
    /// Microseconds.
    now: u64,
    step: u64,
    /// Button, first and last moment.
    presses: Vec<(u32, u64, u64)>,
    /// Taps of the Home key. The raw look does not see them.
    taps: Vec<u64>,
    settings: Settings,
    input: Debounce,
    home: HomeInput,
    /// Actions that reached the driver, and sleeps.
    actions: Vec<HomeAction>,
    sleeps: u32,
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
        let down = |press: &&(u32, u64, u64)| (press.1..press.2).contains(&self.now);
        self.presses.iter().filter(down).fold(0, |all, p| all | p.0)
    }
    /// App::poll_input, or App::poll_deferred inside a pass.
    fn poll(&mut self, defer: bool) {
        self.polls += 1;
        let now = self.ms();
        self.input.update(now, self.raw());
        let taps = self.taps.len();
        self.taps.retain(|&at| at > self.now);
        let frame = &self.input.frame;
        let settings = self.settings;
        let held = frame.held & POWER != 0;
        let sample = Sample {
            now: now as u32,
            held,
            physical: held,
            released: frame.released & POWER != 0,
            shared_release: false,
            duration: self.input.held_ms(now),
            down: false,
        };
        self.home.sample_contact(
            now as u32,
            settings.home.map(|_| HomeContact {
                tapped: self.taps.len() != taps,
                ..HomeContact::default()
            }),
            settings.home.unwrap_or(HomeBindings {
                tap: HomeAction::Ignore,
                double_tap: HomeAction::Ignore,
                long_press: HomeAction::Ignore,
            }),
        );
        let action = self.home.power.update(
            sample,
            settings.hold_limit(),
            settings.short,
            settings.double,
            defer,
        );
        if settings.double != 0 {
            self.home.classified_action(action);
        }
        self.home.finish_frame(action, defer);
    }
    /// The decision of driver.rs after its poll.
    fn dispatch(&mut self) -> Dispatch {
        let power = self.home.power.frame;
        if power.consumed && !power.hold_sleep {
            return Dispatch::Done;
        }
        let awaiting_click = self.settings.double != 0
            && self.settings.short == 1
            && self.input.held_ms(self.ms()) <= 300;
        if power.click_sleep || !awaiting_click && power.hold_sleep {
            self.sleeps += 1;
            return Dispatch::Sleep;
        }
        if power.consumed {
            return Dispatch::Done;
        }
        match self.home.action() {
            // driver.rs reads this flag of one frame, no action keeps it.
            HomeAction::Ignore if self.settings.short == 3 && power.single => {
                self.actions.push(HomeAction::Refresh)
            }
            HomeAction::Ignore => {}
            HomeAction::Home => {
                self.leave();
                return Dispatch::Done;
            }
            action => self.actions.push(action),
        }
        Dispatch::Page
    }
    /// Navigation drops the kept actions.
    fn leave(&mut self) {
        self.exits += 1;
        self.home.reset();
    }
    /// The binding in transfer.rs.
    fn give_way(&mut self, now: bool) -> u32 {
        ((self.look.due(self.ms() as u32) || now)
            && gives_way(self.raw() != 0, self.input.frame.held))
        .into()
    }
}
impl web::Effects for Device {
    fn call(&mut self, operation: web::Call, value: u32) -> u32 {
        // Numbers, so that this file also builds with an older page loop.
        match operation as u32 {
            0 => self.ms() as u32,
            15 => {
                self.leave();
                0
            }
            28 | 35 => 1,
            32 => -50_i32 as u32,
            36 => {
                self.poll(true);
                0
            }
            37 => (self.back.leaves(&self.input.frame) || self.home.action() == HomeAction::Home)
                .into(),
            40 => {
                self.now += self.step;
                0
            }
            53 => self.give_way(value != 0),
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
                self.leave();
                0
            }
            21 => self.give_way(false),
            _ => 0,
        }
    }
    fn publish(&mut self, _: &calibre::State, _: u32) {}
    fn upload(&mut self) -> calibre::Upload {
        calibre::Upload::default()
    }
}

#[derive(Clone)]
struct Case {
    page: Page,
    /// Button, start and length in milliseconds.
    presses: Vec<(u32, u64, u64)>,
    /// Taps of the Home key in milliseconds.
    taps: Vec<u64>,
    settings: Settings,
    /// Microseconds of one pump step and of the driver outside the page.
    step: u64,
    driver: u64,
    /// The button was accepted before the server started.
    inherited: bool,
}
impl Case {
    fn new(page: Page, button: u32, down: u64, length: u64) -> Self {
        Self {
            page,
            presses: vec![(button, down, length)],
            taps: Vec::new(),
            settings: Settings::DEFAULT,
            step: 1000,
            driver: 1500,
            inherited: false,
        }
    }
}
/// Runs until two passes after the last contact, or until the reader sleeps. A click can
/// count 500 ms later. After a Home tap that left the page only the driver goes on.
fn run(case: Case) -> Device {
    let held = if case.inherited { case.presses[0].0 } else { 0 };
    let presses = case.presses.iter();
    let presses: Vec<_> = presses
        .map(|&(button, down, length)| (button, down * 1000, (down + length) * 1000))
        .collect();
    let taps: Vec<_> = case.taps.iter().map(|at| at * 1000).collect();
    let last = presses
        .iter()
        .map(|p| p.2)
        .chain(taps.iter().copied())
        .max();
    let end = last.unwrap_or(0)
        + 2 * case.page.steps() * case.step
        + if case.settings.double != 0 || !case.taps.is_empty() {
            600_000
        } else {
            100_000
        };
    let mut device = Device {
        page: case.page,
        now: 0,
        step: case.step,
        presses,
        taps,
        settings: case.settings,
        input: Debounce {
            last: held,
            ..Debounce::default()
        },
        home: HomeInput::default(),
        actions: Vec::new(),
        sleeps: 0,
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
    while device.now < end && (device.exits == 0 || !case.taps.is_empty()) {
        device.now += case.driver / 3;
        device.poll(false);
        let dispatch = device.dispatch();
        if dispatch == Dispatch::Sleep {
            break;
        }
        device.look = Look::new(device.ms() as u32);
        if dispatch == Dispatch::Page && device.exits == 0 {
            if case.page == Page::Calibre {
                let input = device.input.frame;
                calibre.run(&mut device, 2, input, false);
            } else {
                web.run(&mut device, 2, 0);
            }
        }
        device.now += case.driver - case.driver / 3;
    }
    device
}
/// Microseconds of one pump step. A client that is connected and sends nothing takes
/// the 1 ms wait away.
const STEPS: [u64; 5] = [50, 100, 200, 500, 1000];

/// Presses lost and tried, with the start moved over a whole pass.
fn sweep(page: Page, length: u64, step: u64, driver: u64) -> (u32, u32) {
    let pass = ((page.steps() * step + driver) / 1000).max(60);
    let mut lost = 0;
    for phase in 0..=pass {
        let device = run(Case {
            step,
            driver,
            ..Case::new(page, BACK, phase, length)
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
                for step in STEPS {
                    let (lost, all) = sweep(page, length, step, driver);
                    if lost != 0 {
                        failed.push(format!(
                            "{page:?} {length} ms, step {step} us, driver {driver} us: {lost} of {all}"
                        ));
                    }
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
        for (button, length) in [(BACK, 0), (CONFIRM, 100), (CONFIRM, 900), (POWER, 380)] {
            for down in 600..700 {
                let device = run(Case::new(page, button, down, length));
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
                inherited: true,
                ..Case::new(page, BACK, 0, length)
            });
            assert_eq!(device.exits, 0, "{page:?} {length} ms");
        }
    }
}

/// A second button ends the pass early, so the page asks twice about the frame with
/// the release of the inherited Back.
#[test]
fn another_button_does_not_let_the_inherited_back_leave() {
    for page in PAGES {
        for length in 20..100 {
            for gap in 0..80 {
                let mut case = Case::new(page, BACK, 0, length);
                case.inherited = true;
                case.presses.push((CONFIRM, length + gap, 100));
                assert_eq!(run(case).exits, 0, "{page:?} {length} ms, {gap} ms later");
            }
        }
    }
}

/// Every start time in a pass, on every page.
fn power_sweep(
    settings: Settings,
    lengths: &[u64],
    presses: impl Fn(u64, u64) -> Vec<(u32, u64, u64)>,
    right: impl Fn(&Device) -> bool,
) {
    let mut failed = Vec::new();
    for page in PAGES {
        for driver in [1000, 1500, 6000] {
            for (&length, step) in lengths.iter().flat_map(|l| STEPS.map(|step| (l, step))) {
                let pass = ((page.steps() * step + driver) / 1000).max(60);
                let wrong = |&phase: &u64| {
                    let case = Case {
                        presses: presses(700 + phase, length),
                        settings,
                        step,
                        driver,
                        ..Case::new(page, POWER, 0, 0)
                    };
                    let device = run(case);
                    !(right(&device) && device.exits == 0)
                };
                let wrong = (0..=pass).filter(wrong).count();
                if wrong != 0 {
                    failed.push(format!(
                        "{page:?} {length} ms, step {step} us, driver {driver} us: {wrong} of {}",
                        pass + 1
                    ));
                }
            }
        }
    }
    assert!(failed.is_empty(), "wrong runs:\n{}", failed.join("\n"));
}
fn one(start: u64, length: u64) -> Vec<(u32, u64, u64)> {
    vec![(POWER, start, length)]
}
fn sleeps(device: &Device) -> bool {
    device.sleeps == 1 && device.actions.is_empty()
}
fn nothing(device: &Device) -> bool {
    device.sleeps == 0 && device.actions.is_empty()
}

#[test]
fn every_short_press_sleeps_when_that_is_its_action() {
    let settings = Settings {
        short: 1,
        ..Settings::DEFAULT
    };
    power_sweep(settings, &[60, 80, 150, 250, 400], one, sleeps);
}
/// The driver finds this click in one frame only.
#[test]
fn every_short_press_refreshes_when_that_is_its_action() {
    let settings = Settings {
        short: 3,
        ..Settings::DEFAULT
    };
    power_sweep(settings, &[60, 100, 250], one, |device| {
        device.sleeps == 0 && device.actions == [HomeAction::Refresh]
    });
}
#[test]
fn every_hold_sleeps_and_no_shorter_press_does() {
    power_sweep(Settings::DEFAULT, &[430, 500, 600, 1000], one, sleeps);
    power_sweep(Settings::DEFAULT, &[60, 150, 340, 370], one, nothing);
}
const DOUBLE: Settings = Settings {
    short: 3,
    double: HomeAction::ToggleFrontlight as u8,
    home: None,
};
#[test]
fn a_double_click_gives_its_action_once() {
    let twice = |start, length| {
        vec![
            (POWER, start, length),
            (POWER, start + length + 150, length),
        ]
    };
    power_sweep(DOUBLE, &[60, 100, 150], twice, |device| {
        device.sleeps == 0 && device.actions == [HomeAction::ToggleFrontlight]
    });
}
#[test]
fn a_single_press_gives_its_action_once_beside_a_double_click() {
    power_sweep(DOUBLE, &[60, 100, 250], one, |device| {
        device.sleeps == 0 && device.actions == [HomeAction::Refresh]
    });
    let sleep = Settings { short: 1, ..DOUBLE };
    power_sweep(sleep, &[60, 100, 250], one, sleeps);
}

/// The tap counts 350 ms later, which is often in the update inside a pass.
#[test]
fn a_single_tap_of_the_home_key_is_kept_and_acts_once() {
    for page in PAGES {
        for (tap, actions, exits) in [
            (HomeAction::Refresh, &[HomeAction::Refresh][..], 0),
            (HomeAction::Home, &[][..], 1),
        ] {
            for at in 700..=1210 {
                let device = run(Case {
                    presses: Vec::new(),
                    taps: vec![at],
                    settings: Settings {
                        home: Some(HomeBindings {
                            tap,
                            double_tap: HomeAction::Bookmark,
                            long_press: HomeAction::Ignore,
                        }),
                        ..Settings::DEFAULT
                    },
                    ..Case::new(page, POWER, 0, 0)
                });
                assert_eq!(device.actions, actions, "{page:?} at {at} ms");
                assert_eq!((device.exits, device.sleeps), (exits, 0));
            }
        }
    }
}

#[test]
fn no_press_gives_no_action() {
    for settings in [Settings::DEFAULT, DOUBLE, Settings { short: 1, ..DOUBLE }] {
        power_sweep(settings, &[0], one, nothing);
    }
}

/// While power is down the driver polls every 16 ms and a step.
#[test]
fn power_ends_the_pass() {
    for page in PAGES {
        let polls = |length| run(Case::new(page, POWER, 700, length)).polls;
        let more = polls(380) - polls(0);
        assert!((15..=30).contains(&more), "{page:?}: {more} more polls");
    }
}
