// This fixture uses the test HAL, which excludes the firmware SD and font bindings.
#![cfg(test)]
#![feature(optimize_attribute)]
#![allow(dead_code)]
#[path = "../../rust/crates/xp-ffi/src/hal/mod.rs"]
mod hal;
#[path = "../runtime_hal/settings.rs"]
mod settings;
use input::{Feedback, HomeAction, HomeBindings, HomeContact, HomeInput};
use std::cell::RefCell;
use xp_ui::app::input;
mod abi {
    pub(crate) type XpEpubLeaves = crate::Leaves;
    pub struct XpEpubInputFacts;
    #[repr(C)]
    pub struct XpEpubPopupInput {
        pub active: u8,
        pub changed: u8,
        pub consumed: u8,
    }
    pub type Input = xp_ui::model::Input;
    #[derive(Default)]
    pub struct MappedSnapshot {
        pub input: Input,
        pub suppressed_release: u8,
        pub has_home_key: u8,
        pub home_key_tapped: u8,
        pub home_key_long_pressed: u8,
        pub home_key_pressed: u8,
        pub power_released: u8,
        pub power_held: u8,
        pub power_physical: u8,
        pub power_held_ms: u32,
        pub physical_down: u8,
        pub shared_confirm_release: u8,
    }
    pub struct Runtime {
        pub input_poll: unsafe extern "C" fn(u8, u8) -> crate::hal::gpio::Poll,
        pub input_mapped_query: unsafe extern "C" fn(u8, u8, u8, u8, *mut MappedSnapshot),
        pub input_power_suppressed: unsafe extern "C" fn(u8),
        pub touch_feedback: unsafe extern "C" fn(u8),
    }
}
struct Settings {
    home_tap: u8,
    home_double: u8,
    home_long: u8,
    short_power: u8,
    double_power: u8,
    can_double_power: u8,
    power_duration: u32,
}
struct App {
    epub: Leaves,
    runtime: abi::Runtime,
    input: RefCell<HomeInput>,
}
impl App {
    fn settings(&self) -> Settings {
        TRACE.with_borrow_mut(|trace| trace.push("settings"));
        Settings {
            home_tap: 0,
            home_double: 10,
            home_long: 9,
            short_power: SHORT.get(),
            double_power: 0,
            can_double_power: 1,
            power_duration: 400,
        }
    }
}
#[path = "../../rust/crates/xp-ffi/src/app/input_ports.rs"]
mod input_ports;
thread_local! {
    static CONTACT: std::cell::Cell<Option<u8>> = const { std::cell::Cell::new(None) };
    static POPUP_CALLS: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static TRACE: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
    static STATE: RefCell<[u8; 4]> = const { RefCell::new([0; 4]) };
    static LONG_HOME: RefCell<bool> = const { RefCell::new(false) };
    static EXPECTED_ACTION: RefCell<u8> = const { RefCell::new(7) };
    static ACTION: RefCell<u8> = const { RefCell::new(1) };
    static SHORT: std::cell::Cell<u8> = const { std::cell::Cell::new(7) };
    static SHARED: std::cell::Cell<u8> = const { std::cell::Cell::new(1) };
}
unsafe extern "C" fn poll(phase: u8, shared: u8) -> hal::gpio::Poll {
    match phase {
        0 => {
            assert_eq!(shared, SHARED.get());
            TRACE.with_borrow_mut(|trace| {
                trace.retain(|entry| *entry != "settings"); // poll_deferred reads the shared mode first.
                trace.push("sdk")
            });
            hal::gpio::Poll {
                state: STATE.with(|state| state.as_ptr().cast()),
                buttons: 2,
                usb: true,
            }
        }
        1 => {
            // The real Rust HAL update must have run between raw polling and feedback.
            STATE.with_borrow(|state| assert_eq!(*state, [1, 1, 2, 1]));
            TRACE.with_borrow_mut(|trace| trace.push("haptic"));
            hal::gpio::Poll {
                state: std::ptr::null_mut(),
                buttons: 0,
                usb: false,
            }
        }
        _ => panic!("unexpected phase"),
    }
}
unsafe extern "C" fn query(
    physical: u8,
    full: u8,
    consume: u8,
    home: u8,
    out: *mut abi::MappedSnapshot,
) {
    assert_eq!((full, consume), (0, 0));
    *out = abi::MappedSnapshot::default();
    if physical == 0 {
        TRACE.with_borrow_mut(|trace| trace.push("home-snapshot"));
        (*out).power_released = 1;
        if LONG_HOME.with_borrow(|value| *value) {
            (*out).has_home_key = 1;
            (*out).home_key_long_pressed = 1;
        }
    } else {
        TRACE.with_borrow_mut(|trace| trace.push("physical-snapshot"));
        EXPECTED_ACTION.with_borrow(|expected| assert_eq!(home, *expected)); // Direct input_polled policy ran before the returned frame.
    }
    ACTION.with_borrow_mut(|value| *value = home);
}
unsafe extern "C" fn suppressed(value: u8) {
    assert_eq!(value, 0);
}
unsafe extern "C" fn feedback(long: u8) {
    assert_eq!(long, 1);
    TRACE.with_borrow_mut(|trace| trace.push("long-feedback"));
}
fn test_app() -> App {
    App {
        epub: Leaves {
            popup_input,
            input_sources: source,
            input_pressed: unused_pressed,
            input_facts: unused_facts,
            input_snapshot: unused_snapshot,
        },
        runtime: abi::Runtime {
            input_poll: poll,
            input_mapped_query: query,
            input_power_suppressed: suppressed,
            touch_feedback: feedback,
        },
        input: RefCell::new(HomeInput::default()),
    }
}

#[test]
fn shipping_poll_composes_edges_home_and_next_snapshot_once() {
    TRACE.with_borrow_mut(Vec::clear);
    STATE.with_borrow_mut(|state| *state = [0; 4]);
    let app = test_app();
    app.poll_input(true);
    assert_eq!(app.input.borrow().action(), HomeAction::Bookmark);
    TRACE.with_borrow(|trace| {
        assert_eq!(
            *trace,
            [
                "sdk",
                "haptic",
                "home-snapshot",
                "settings",
                "finish",
                "physical-snapshot"
            ]
        )
    });
}

mod app {
    pub(super) use super::buttons;
    use std::rc::Rc;

    thread_local! {
        static APP: Rc<super::App> = Rc::new(super::test_app());
    }

    pub(super) fn app() -> Option<Rc<super::App>> {
        Some(APP.with(Rc::clone))
    }

    pub unsafe fn home_action() -> u8 {
        super::ACTION.with_borrow(|value| *value)
    }
}
use xp_ui::reader::input::{Query, Services};
#[repr(C)]
struct NativeQuery {
    mapped: *const core::ffi::c_void,
    tilt: *mut hal::tilt::Tilt,
    home: u8,
}
#[repr(C)]
struct Tilt {
    times: [u32; 4],
    available: bool,
    forward: bool,
    back: bool,
    activity: bool,
    in_tilt: bool,
    awake: bool,
}
thread_local! {
    static TILT: RefCell<Tilt> = const { RefCell::new(Tilt { times: [0; 4], available: false, forward: true, back: true, activity: true, in_tilt: false, awake: false }) };
    static SOURCE_READS: RefCell<usize> = const { RefCell::new(0) };
}
struct EpubSession {
    leaves: &'static Leaves,
    input_services: std::cell::OnceCell<&'static Services>,
}
struct Leaves {
    popup_input: unsafe extern "C" fn(*mut core::ffi::c_void, u8, *mut abi::XpEpubPopupInput),
    input_sources: unsafe extern "C" fn() -> *const Services,
    input_pressed: extern "C" fn(u32) -> u8,
    input_facts: unsafe extern "C" fn(u8, *mut abi::XpEpubInputFacts),
    input_snapshot: unsafe extern "C" fn(u8, *mut xp_ui::model::Input),
}
#[path = "../../rust/crates/xp-ffi/src/app/epub/input_ports.rs"]
mod reader_input_ports;
thread_local! {
    static SHARED_HOLD: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
}
mod readings {
    pub(super) fn shared_back() -> bool {
        super::SHARED_HOLD.get().is_some()
    }
}
unsafe extern "C" fn source_read(ctx: *mut core::ffi::c_void, query: u8) -> u32 {
    let ctx = &mut *ctx.cast::<NativeQuery>();
    assert!(ctx.mapped.is_null());
    if let Some(ms) = SHARED_HOLD.get() {
        assert_eq!(query, Query::HeldMs as u8);
        assert_eq!(ctx.home, 1);
        return ms;
    }
    if query == Query::TiltNext as u8 || query == Query::TiltPrev as u8 {
        ctx.tilt = TILT.with(|tilt| tilt.as_ptr().cast());
        return 0;
    }
    u32::from(ctx.home)
}
// Inject a distinguishable result for each live Home action. Physical
// mapping and the real latch operations run separately in mapping.py.
mod buttons {
    use super::{SHARED_HOLD, TRACE};
    pub fn reader(mask: u32, query: u8, threshold: u32, home: u8) -> u8 {
        assert_eq!(mask, xp_ui::model::BACK);
        assert_eq!(query, u8::from(SHARED_HOLD.get().is_some()));
        assert_eq!(threshold, 0);
        home
    }
    pub fn finish() {
        TRACE.with_borrow(|trace| {
            assert_eq!(trace[..4], ["sdk", "haptic", "home-snapshot", "settings"])
        });
        TRACE.with_borrow_mut(|trace| trace.push("finish"));
    }
    pub fn sample(_: u8, _: &mut xp_ui::model::Input) {
        unreachable!()
    }
    pub fn consume() -> bool {
        unreachable!()
    }
    pub fn slot(index: u32) -> u32 {
        index
    }
    pub fn popup(home: u8) -> u8 {
        super::POPUP_CALLS.with_borrow_mut(|log| log.push(0x40 | home));
        1 << home
    }
    pub fn nav_swapped() -> bool {
        unreachable!()
    }
}
unsafe extern "C" fn source_tap(_: *mut core::ffi::c_void, x: *mut i32, y: *mut i32) -> u8 {
    *x = 3;
    *y = 7;
    1
}
unsafe extern "C" fn source() -> *const Services {
    SOURCE_READS.with_borrow_mut(|value| *value += 1);
    // Same process-lifetime table contract as firmware; the fixture intentionally leaks one table.
    Box::into_raw(Box::new(Services {
        context: core::ptr::null_mut(),
        read: Some(source_read),
        button: None,
        tap: Some(source_tap),
    }))
}
unsafe extern "C" fn popup_input(
    _: *mut core::ffi::c_void,
    home: u8,
    out: *mut abi::XpEpubPopupInput,
) {
    POPUP_CALLS.with_borrow_mut(|log| log.push(home));
    out.write(abi::XpEpubPopupInput {
        active: u8::from(CONTACT.get().is_some()),
        changed: home,
        consumed: CONTACT.get().unwrap_or_default(),
    });
}
#[test]
fn crash_reads_a_mapped_back_press_without_a_reader_session() {
    let leaves = Leaves {
        popup_input,
        input_sources: source,
        input_pressed: unused_pressed,
        input_facts: unused_facts,
        input_snapshot: unused_snapshot,
    };
    for home in [0, 1] {
        ACTION.with_borrow_mut(|value| *value = home);
        assert_eq!(leaves.back_pressed(), home != 0);
    }
}

#[test]
fn reader_services_cache_only_address_and_consume_tilt_lazily() {
    let leaves = Box::leak(Box::new(Leaves {
        popup_input,
        input_sources: source,
        input_pressed: unused_pressed,
        input_facts: unused_facts,
        input_snapshot: unused_snapshot,
    }));
    let session = EpubSession {
        leaves,
        input_services: std::cell::OnceCell::new(),
    };
    let first = session.input_services();
    // SAFETY: the leaked table and the mock popup live for the entire test.
    // Each probe borrows its output only during the synchronous call.
    let (popup_input, button, read, tap) = unsafe {
        (
            || {
                session
                    .leaves
                    .popup_input(core::ptr::NonNull::dangling())
                    .changed
            },
            |mask, query| first.button.unwrap()(first.context, mask, query, 0),
            |s: &Services, query| s.read.unwrap()(s.context, query),
            |s: &Services, x: &mut i32, y: &mut i32| s.tap.unwrap()(s.context, x, y),
        )
    };
    ACTION.with_borrow_mut(|value| *value = 5);
    assert_eq!(popup_input(), 5);
    assert_eq!(read(&first, Query::HeldMs as u8), 5);
    ACTION.with_borrow_mut(|value| *value = 1);
    assert_eq!(popup_input(), 1);
    assert_eq!(button(1, 0), 1);
    ACTION.with_borrow_mut(|value| *value = 5);
    use xp_ui::reader::input::ButtonQuery;
    for (ms, expected) in [(999, 5), (1000, 0), (1001, 0)] {
        SHARED_HOLD.set(Some(ms));
        assert_eq!(button(xp_ui::model::BACK, ButtonQuery::Long as u8), 0);
        assert_eq!(
            button(xp_ui::model::BACK, ButtonQuery::Release as u8),
            expected
        );
    }
    SHARED_HOLD.set(None);
    let power_release = || button(xp_ui::model::POWER, ButtonQuery::Release as u8);
    assert_eq!(power_release(), 0);
    app::app().unwrap().input.borrow_mut().power.frame.single = true;
    ACTION.with_borrow_mut(|value| *value = 0);
    assert_eq!(power_release(), 1);
    ACTION.with_borrow_mut(|value| *value = 1);
    assert_eq!(read(&first, Query::TiltNext as u8), 1);
    assert_eq!(read(&first, Query::TiltNext as u8), 0);
    TILT.with_borrow(|tilt| assert!(tilt.back && tilt.activity));
    let second = session.input_services();
    assert_eq!(first.context, second.context);
    assert_eq!(read(&second, Query::TiltPrev as u8), 1);
    let (mut x, mut y) = (0, 0);
    assert_eq!(tap(&second, &mut x, &mut y), 1);
    assert_eq!((x, y), (3, 7));
    SOURCE_READS.with_borrow(|value| assert_eq!(*value, 1));
}

extern "C" fn unused_pressed(_: u32) -> u8 {
    unreachable!()
}
unsafe extern "C" fn unused_facts(_: u8, _: *mut abi::XpEpubInputFacts) {
    panic!("unused");
}
unsafe extern "C" fn unused_snapshot(_: u8, _: *mut xp_ui::model::Input) {
    panic!("unused");
}

#[test]
fn native_transfer_defers_home_until_next_poll_without_repeating_feedback() {
    let app = test_app();
    LONG_HOME.with_borrow_mut(|value| *value = true);
    app.input_polled(true);
    assert_eq!(app.input.borrow().action(), HomeAction::ReaderMenu);
    TRACE.with_borrow(|trace| assert_eq!(*trace, ["home-snapshot", "settings", "long-feedback"]));
    TRACE.with_borrow_mut(Vec::clear);
    LONG_HOME.with_borrow_mut(|value| *value = false);
    EXPECTED_ACTION.with_borrow_mut(|value| *value = HomeAction::ReaderMenu as u8);
    app.poll_input(true);
    assert_eq!(app.input.borrow().action(), HomeAction::ReaderMenu);
    TRACE.with_borrow(|trace| {
        assert_eq!(
            *trace,
            [
                "sdk",
                "haptic",
                "home-snapshot",
                "settings",
                "finish",
                "physical-snapshot"
            ]
        )
    });
}

#[test]
fn transfer_poll_follows_the_shared_mode_and_keeps_its_action_once() {
    let app = test_app();
    let poll = |deferred: bool, shared: u8, expected: HomeAction| {
        TRACE.with_borrow_mut(Vec::clear);
        STATE.with_borrow_mut(|state| *state = [0; 4]);
        SHARED.set(shared);
        EXPECTED_ACTION.with_borrow_mut(|value| *value = expected as u8);
        if deferred {
            app.poll_deferred();
        } else {
            app.poll_input(shared != 0);
        }
        assert_eq!(app.input.borrow().action(), expected);
    };
    let long_home = |value| LONG_HOME.with_borrow_mut(|long| *long = value);

    SHORT.set(1); // Short press: sleep. Only then a power click is shared.
    poll(true, 1, HomeAction::Ignore);
    SHORT.set(7);
    long_home(true);
    poll(true, 0, HomeAction::ReaderMenu); // Visible in its own frame,
    long_home(false);
    poll(true, 0, HomeAction::Bookmark);
    poll(false, 1, HomeAction::ReaderMenu); // and again for the driver, once.
    poll(false, 1, HomeAction::Bookmark);

    // Navigation drops the kept action.
    long_home(true);
    poll(true, 0, HomeAction::ReaderMenu);
    app.input.borrow_mut().reset();
    long_home(false);
    poll(false, 1, HomeAction::Bookmark);
}

// Native reader fixtures use the frozen tap and swipe predicates now that
// the old gesture-only export has no shipping caller.
#[test]
fn gesture_predicates_match_the_native_reader() {
    for value in 0..=u8::MAX {
        let tap = matches!(value, 0 | 1 | 3);
        let swipe = matches!(value, 0 | 2);
        assert_eq!(
            xp_ui::reader::input::gesture(value),
            u8::from(tap) | u8::from(swipe) << 1
        );
    }
}

#[test]
fn popup_checks_edges_only_when_contact_did_not_take_the_frame() {
    let app = test_app();
    ACTION.with_borrow_mut(|home| *home = 2);
    for (contact, expected) in [
        (None, &[2][..]),
        (Some(1), &[2][..]),
        (Some(0), &[2, 0x42, 0x84][..]),
    ] {
        CONTACT.set(contact);
        POPUP_CALLS.with_borrow_mut(Vec::clear);
        // SAFETY: The fixture never accesses or retains the mock handle.
        unsafe { app.epub.popup_input(core::ptr::NonNull::dangling()) };
        POPUP_CALLS.with_borrow(|log| assert_eq!(log, expected));
    }
}
